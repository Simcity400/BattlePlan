mod balance;
mod characters;
pub(super) mod decisions;
pub(super) mod leaders;
pub(super) mod power;
mod roles;
mod stability;
pub(super) use stability::WAR_SUPPORT;
mod visibility;

use super::{Block, Game, Result, Snapshot, appearance::PARTY};
pub(super) use characters::{COUNTRY_CHARACTERS, COUNTRY_ROSTER};
use engine_native::cpolitical_party_layout as party;
use engine_native_memory::country_identity::Country;
use engine_native_parts::{
    autonomy_state_definition, ccurrent_autonomy_status_layout as autonomy, cidea, cideology_group,
    cpolitical_status_layout::RULING_PARTY,
};
use engine_native_politics::{
    ccurrent_autonomy_status as scores, cpolitical_party as names, cpolitical_status as status,
};
use engine_sites::Rva;
use replay_data::rows::{
    ActiveIdeaRow, AutonomyRow, PoliticalPartyRow, PoliticsRow, Recorded, TableId, TableRows,
    TimedIdeaRow,
};

const IDEOLOGY_GROUP: Rva = Rva(0x43acc50);
const AUTONOMY: Rva = Rva(0x436e6f8);
const AUTONOMY_STATE: Rva = Rva(0x436e5f0);
const IDEA: Rva = Rva(0x43ac768);
const TIMED_IDEA: Rva = Rva(0x43adc20);
const CURRENT_AUTONOMY: usize = 0x3a0;
const CAPITAL: usize = 0xff0;
const ORIGINAL_CAPITAL: usize = 0xff4;

#[derive(Default)]
pub(super) struct Politics {
    governments: Vec<PoliticsRow>,
    parties: Vec<PoliticalPartyRow>,
    autonomy: Vec<AutonomyRow>,
    ideas: Vec<ActiveIdeaRow>,
    timed: Vec<TimedIdeaRow>,
}

impl Game {
    pub(super) fn governance(
        &self,
        state: usize,
        countries: &[Country],
        hour: i32,
        full: bool,
        snapshot: &mut Snapshot,
    ) {
        self.characters(state, countries, hour, full, snapshot);
        self.stability(state, countries, hour, snapshot);
        snapshot.record(
            TableId::ActiveAbilities,
            self.active_abilities(state, countries),
        );
        self.power_balances(state, countries, snapshot);
    }

    pub(super) fn party(
        &self,
        pointer: usize,
        country: u32,
        ruling: usize,
    ) -> Result<PoliticalPartyRow> {
        let body = Block::<{ names::POPULARITY + 8 }>(self.field(pointer, 0)?);
        if body.pointer(0)? != self.site(PARTY)? {
            return Err("native political party type mismatch");
        }
        let group = body.pointer(party::IDEOLOGY_GROUP)?;
        let ideology = Block::<{ cideology_group::TOKEN + 32 }>(self.field(group, 0)?);
        let id = body.field(party::ID)?;
        if ideology.pointer(0)? != self.site(IDEOLOGY_GROUP)?
            || ideology.field::<u32>(cideology_group::ID)? != id
        {
            return Err("native party and ideology identity mismatch");
        }
        Ok(PoliticalPartyRow {
            country,
            id,
            popularity: body.field(names::POPULARITY)?,
            is_ruling: u8::from(pointer == ruling),
            token: ideology.text(self, group, cideology_group::TOKEN)?,
            tag: body.field(names::TAG)?,
            name_default: body.field(names::NAME_DEFAULT)?,
            name: body.text(self, pointer, names::NAME)?,
            long_name: body.text(self, pointer, names::LONG_NAME)?,
        })
    }

    pub(super) fn autonomy(
        &self,
        country: Country,
        diplomacy: usize,
    ) -> Result<Option<AutonomyRow>> {
        let object = self.pointer(diplomacy, CURRENT_AUTONOMY)?;
        if object == 0 {
            return Ok(None);
        }
        self.check(object, AUTONOMY, "native autonomy status type mismatch")?;
        if self.pointer(object, autonomy::SUBJECT_COUNTRY)? != country.pointer {
            return Err("native autonomy belongs to another country");
        }
        let name = |offset| {
            let definition = self.pointer(object, offset)?;
            if definition == 0 {
                return Ok(None);
            }
            self.check(
                definition,
                AUTONOMY_STATE,
                "native autonomy definition type mismatch",
            )?;
            self.text(definition + autonomy_state_definition::NAME)
                .map(Some)
        };
        Ok(Some(AutonomyRow {
            subject: country.id,
            score: self.field(object, scores::SCORE)?,
            lower_score: self.field(object, scores::LOWER_SCORE)?,
            upper_score: self.field(object, scores::UPPER_SCORE)?,
            last_modified_bits: self.field(object, scores::LAST_MODIFIED_HOUR)?,
            state: name(autonomy::STATE)?.ok_or("missing native autonomy definition")?,
            previous: name(scores::PREVIOUS_STATE)?,
            next: name(scores::NEXT_STATE)?,
        }))
    }

    fn idea(&self, pointer: usize) -> Result<Vec<u8>> {
        self.check(pointer, IDEA, "native idea type mismatch")?;
        self.text(pointer + cidea::TOKEN)
    }
}

impl Politics {
    pub(super) fn country(
        &mut self,
        game: &Game,
        country: Country,
        object: usize,
        diplomacy: usize,
    ) -> Result<Option<u32>> {
        if let Some(row) = game.autonomy(country, diplomacy)? {
            self.autonomy.push(row);
        }
        let ruling = game.pointer(object, RULING_PARTY)?;
        let mut ruling_party = None;
        for pointer in game.pointers(object, status::PARTIES)? {
            let party = game.party(pointer, country.id, ruling)?;
            if pointer == ruling {
                ruling_party = Some(party.id);
            }
            self.parties.push(party);
        }
        if ruling != 0 && ruling_party.is_none() {
            return Err("native ruling party outside country's party list");
        }
        game.check(
            object + status::LAST_ELECTION - 8,
            super::DATE,
            "invalid native last election date",
        )?;
        let last_election = game.field(object, status::LAST_ELECTION)?;
        let interval = game.field(object, status::ELECTION_FREQUENCY)?;
        let has_elections =
            game.field::<u8>(object, status::ELECTIONS_ALLOWED)? != 0 && interval > 0;
        let next = if has_elections && status::needs_election_cache(last_election) {
            game.check(
                object + status::NEXT_ELECTION_CACHE - 8,
                super::DATE,
                "invalid native next election date",
            )?;
            Some(game.field(object, status::NEXT_ELECTION_CACHE)?)
        } else {
            None
        };
        self.governments.push(PoliticsRow {
            country: country.id,
            capital: game.field(country.pointer, CAPITAL)?,
            original_capital: game.field(country.pointer, ORIGINAL_CAPITAL)?,
            ruling_party,
            last_election,
            election_interval: Recorded::Value(interval),
            has_elections: Recorded::Value(has_elections),
            next_election_cache: Recorded::Value(next),
            election_frequency: Default::default(),
            elections_allowed: Default::default(),
        });
        for (ordinal, pointer) in game
            .pointers(object, status::IDEAS)?
            .into_iter()
            .enumerate()
        {
            self.ideas.push(ActiveIdeaRow {
                country: country.id,
                ordinal: ordinal as u32,
                token: game.idea(pointer)?,
            });
        }
        let timed = game.array(object, status::TIMED_IDEAS, status::TIMED_IDEA_STRIDE)?;
        for ordinal in 0..timed.count {
            let entry = timed
                .element(ordinal, status::TIMED_IDEA_STRIDE)
                .ok_or("invalid native timed idea")?;
            game.check(entry, TIMED_IDEA, "native timed idea type mismatch")?;
            self.timed.push(TimedIdeaRow {
                country: country.id,
                ordinal,
                token: game.idea(game.pointer(entry, 8)?)?,
                days: game.field(entry, 16)?,
            });
        }
        Ok(ruling_party)
    }

    pub(super) fn publish(mut self, tables: &mut Vec<TableRows>) {
        self.parties
            .sort_unstable_by_key(|row| (row.country, row.id));
        tables.extend([
            TableRows::Politics(self.governments),
            TableRows::PoliticalParties(self.parties),
            TableRows::Autonomy(self.autonomy),
            TableRows::ActiveIdeas(self.ideas),
            TableRows::TimedIdeas(self.timed),
        ]);
    }
}
