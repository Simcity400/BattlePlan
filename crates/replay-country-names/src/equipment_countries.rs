use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};

use replay_data::{rows::Recorded, rows::TableSchema, rows::tables};
use replay_frame::{frame::DecodedFrame, frame::DecodedSource, frame::TableView};

fn rows<T: TableSchema>(frame: &dyn DecodedSource) -> io::Result<(&[T::Row], bool)> {
    fn typed<T: TableSchema>(
        rows: &replay_data::rows::TableRows,
        hour: replay_data::Hour,
    ) -> io::Result<&[T::Row]> {
        rows.rows::<T>().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("hour {hour} {:?} contains another table's rows", T::ID),
            )
        })
    }
    let typed = |rows| typed::<T>(rows, frame.hour());
    match frame.view(T::ID.index()) {
        TableView::Complete(rows) => Ok((typed(rows)?, true)),
        TableView::Truncated { rows, .. } => Ok((typed(rows)?, false)),
        TableView::Unavailable { .. } | TableView::NotRecorded { .. } => Ok((&[], false)),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelCountry {
    pub tag: String,
    pub cosmetic: String,
    pub graphical_culture: Option<String>,
    pub original_tag: Option<String>,
    pub original_graphical_culture: Option<String>,
    pub ruling_ideology: Option<Option<String>>,
}

pub fn read(frame: &dyn DecodedSource) -> io::Result<BTreeMap<u32, ModelCountry>> {
    let links: BTreeMap<u32, u32> = frame
        .complete::<tables::CountryLinks>()?
        .iter()
        .map(|row| (row.id, row.canonical_slot))
        .collect();
    let countries = frame.complete::<tables::Countries>()?;
    let by_tag: BTreeMap<&[u8], u32> = countries
        .iter()
        .map(|row| (row.tag.as_slice(), row.canonical_slot))
        .collect();
    let appearance: BTreeMap<u32, _> = rows::<tables::CountryAppearance>(frame)?
        .0
        .iter()
        .filter_map(|row| Some((*links.get(&row.country)?, row)))
        .collect();
    let (parties, parties_known) = rows::<tables::PoliticalParties>(frame)?;
    let mut ideology = BTreeMap::new();
    for party in parties {
        if party.is_ruling != 0
            && let Some(slot) = links.get(&party.country)
        {
            ideology.insert(*slot, std::str::from_utf8(&party.token).ok());
        }
    }
    let culture = |slot: &u32| {
        appearance
            .get(slot)
            .and_then(|row| std::str::from_utf8(&row.graphical_culture).ok())
            .map(str::to_owned)
    };
    Ok(countries
        .iter()
        .filter_map(|country| {
            let slot = country.canonical_slot;
            let row = appearance.get(&slot)?;
            let tag = std::str::from_utf8(&country.tag).ok()?;
            if tag.is_empty() {
                return None;
            }
            let (original_tag, original_graphical_culture) = if row.name_tag.is_empty() {
                (Some(tag.to_owned()), culture(&slot))
            } else {
                match by_tag.get(row.name_tag.as_slice()) {
                    Some(original) => (
                        std::str::from_utf8(&row.name_tag).ok().map(str::to_owned),
                        culture(original),
                    ),
                    None => (None, None),
                }
            };
            Some((
                slot,
                ModelCountry {
                    tag: tag.to_owned(),
                    cosmetic: std::str::from_utf8(&row.cosmetic_tag).ok()?.to_owned(),
                    graphical_culture: culture(&slot),
                    original_tag,
                    original_graphical_culture,
                    ruling_ideology: match ideology.get(&slot) {
                        _ if !parties_known => None,
                        None => Some(None),
                        Some(&token) => token.map(|token| Some(token.to_owned())),
                    },
                },
            ))
        })
        .collect())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CountryContext {
    pub country_tag: String,
    pub faction_tags: Vec<String>,
    pub capital_continent: Result<Option<String>, String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Prepared {
    slots: BTreeMap<u32, u32>,
    contexts: BTreeMap<u32, CountryContext>,
    capital_states: BTreeMap<u32, u32>,
    capital_continent_tokens: BTreeMap<u32, u32>,
}

impl Prepared {
    pub fn heap(&self) -> usize {
        let text = |text: &String| std::mem::size_of::<String>() + text.len();
        self.slots.len() * 2 * std::mem::size_of::<u32>()
            + self.capital_states.len() * 2 * std::mem::size_of::<u32>()
            + self.capital_continent_tokens.len() * 2 * std::mem::size_of::<u32>()
            + self
                .contexts
                .values()
                .map(|context| {
                    std::mem::size_of::<(u32, CountryContext)>()
                        + context.country_tag.len()
                        + context.faction_tags.iter().map(text).sum::<usize>()
                        + match &context.capital_continent {
                            Ok(continent) => continent.as_ref().map_or(0, String::len),
                            Err(why) => why.len(),
                        }
                })
                .sum::<usize>()
    }

    pub fn read(
        frame: &DecodedFrame,
        state_continent: impl Fn(u32) -> Result<Option<String>, String>,
    ) -> Result<Self, String> {
        let error = |error: io::Error| error.to_string();
        let links = frame.complete::<tables::CountryLinks>().map_err(error)?;
        let countries = frame.complete::<tables::Countries>().map_err(error)?;
        let politics = frame.complete::<tables::Politics>().map_err(error)?;
        let factions = frame.complete::<tables::Factions>().map_err(error)?;
        let members = frame.complete::<tables::FactionMembers>().map_err(error)?;
        let states = frame.complete::<tables::States>().map_err(error)?;
        let lexical: Result<BTreeMap<u32, &[u8]>, String> = frame
            .complete::<tables::LexicalTokens>()
            .map(|rows| {
                rows.iter()
                    .map(|row| (row.token, row.literal.as_slice()))
                    .collect()
            })
            .map_err(|why| why.to_string());

        let slots: BTreeMap<u32, u32> = links
            .iter()
            .map(|row| (row.id, row.canonical_slot))
            .collect();
        let slot = |raw: u32, what: &str| {
            slots
                .get(&raw)
                .copied()
                .ok_or_else(|| format!("{what} country {raw} has no CountryLinks row"))
        };
        let mut tags = BTreeMap::new();
        for country in countries {
            let tag = std::str::from_utf8(&country.tag)
                .map_err(|_| format!("country {} tag is not UTF-8", country.id))?;
            if tags
                .insert(country.canonical_slot, tag.to_owned())
                .is_some()
            {
                return Err(format!("duplicate country slot {}", country.canonical_slot));
            }
        }
        let mut capital_by_slot = BTreeMap::new();
        for row in politics {
            let capital = if row.original_capital != 0 {
                row.original_capital
            } else {
                row.capital
            };
            if capital_by_slot
                .insert(slot(row.country, "Politics")?, capital)
                .is_some()
            {
                return Err(format!("duplicate Politics for country {}", row.country));
            }
        }
        let states_by_id: BTreeMap<u32, _> = states.iter().map(|row| (row.id, row)).collect();
        let faction_ids: BTreeSet<u64> = factions.iter().map(|row| row.id).collect();
        let mut rosters: BTreeMap<u64, Vec<(u32, u32)>> = BTreeMap::new();
        let mut membership = BTreeMap::new();
        for member in members {
            if !faction_ids.contains(&member.faction) {
                return Err(format!(
                    "FactionMembers faction {} is absent",
                    member.faction
                ));
            }
            let member_slot = slot(member.country, "FactionMembers")?;
            if membership.insert(member_slot, member.faction).is_some() {
                return Err(format!("country slot {member_slot} has two factions"));
            }
            rosters
                .entry(member.faction)
                .or_default()
                .push((member.ordinal, member_slot));
        }
        let mut faction_tags = BTreeMap::new();
        for (faction, mut roster) in rosters {
            roster.sort_by_key(|(ordinal, _)| *ordinal);
            let mut ordered = Vec::with_capacity(roster.len());
            for (expected, &(ordinal, member)) in roster.iter().enumerate() {
                if ordinal != expected as u32 {
                    return Err(format!("faction {faction} has an incomplete member order"));
                }
                ordered.push(
                    tags.get(&member)
                        .ok_or_else(|| format!("faction {faction} member slot {member} is absent"))?
                        .clone(),
                );
            }
            faction_tags.insert(faction, ordered);
        }
        let mut contexts = BTreeMap::new();
        let mut capital_states = BTreeMap::new();
        let mut capital_continent_tokens = BTreeMap::new();
        for (country_slot, tag) in tags {
            let capital = *capital_by_slot
                .get(&country_slot)
                .ok_or_else(|| format!("country slot {country_slot} has no Politics row"))?;
            let capital_continent = if capital <= 0 {
                Ok(None)
            } else if let Some(state) = states_by_id.get(&(capital as u32)) {
                capital_states.insert(country_slot, capital as u32);
                match state.continent {
                    Recorded::Value(Some(0)) => Ok(None),
                    Recorded::Value(Some(token)) => {
                        capital_continent_tokens.insert(country_slot, token);
                        match &lexical {
                            Ok(tokens) => match tokens.get(&token) {
                                Some(literal) => std::str::from_utf8(literal)
                                    .map(|text| Some(text.to_ascii_lowercase()))
                                    .map_err(|_| {
                                        format!(
                                            "capital state {capital} continent token {token} is not UTF-8"
                                        )
                                    }),
                                None => Err(format!(
                                    "capital state {capital} continent token {token} has no recorded spelling"
                                )),
                            },
                            Err(why) => Err(format!(
                                "capital state {capital} continent spelling is unavailable: {why}"
                            )),
                        }
                    }
                    Recorded::Value(None) => Err(format!(
                        "capital state {capital} continent capture unavailable"
                    )),
                    Recorded::NotRecorded => state_continent(capital as u32),
                }
            } else {
                Ok(None)
            };
            contexts.insert(
                country_slot,
                CountryContext {
                    country_tag: tag,
                    faction_tags: membership
                        .get(&country_slot)
                        .and_then(|faction| faction_tags.get(faction))
                        .cloned()
                        .unwrap_or_default(),
                    capital_continent,
                },
            );
        }
        Ok(Self {
            slots,
            contexts,
            capital_states,
            capital_continent_tokens,
        })
    }

    pub fn slot(&self, country_ref: u32) -> Option<u32> {
        if (country_ref as i32) <= 0 {
            return None;
        }
        self.slots.get(&country_ref).copied()
    }

    pub fn capital_state(&self, country_ref: u32) -> Option<u32> {
        let slot = self.slot(country_ref)?;
        self.capital_states.get(&slot).copied()
    }

    pub fn capital_continent_token(&self, country_ref: u32) -> Option<u32> {
        let slot = self.slot(country_ref)?;
        self.capital_continent_tokens.get(&slot).copied()
    }

    pub fn context(&self, country_ref: u32) -> Result<Option<&CountryContext>, String> {
        if (country_ref as i32) <= 0 {
            return Ok(None);
        }
        let slot = self
            .slots
            .get(&country_ref)
            .ok_or_else(|| format!("country reference {country_ref} has no CountryLinks row"))?;
        self.contexts.get(slot).map(Some).ok_or_else(|| {
            format!("country reference {country_ref} resolves to absent slot {slot}")
        })
    }
}
