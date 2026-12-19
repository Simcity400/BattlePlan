use super::super::super::appearance::LEADER;
use super::super::{
    IDEOLOGY_GROUP,
    characters::{COUNTRY_CHARACTERS, COUNTRY_ROSTER},
    cideology_group, status,
};
use super::{Block, Country, CountrySources, Game, Result, TRACKED, TableRows, party};
use engine_native::{
    ccountry, cdynamic_modifier, cdynamic_modifier_container as container, cmodifier,
    dynamic_modifier_entry as entry, modifier_accumulator,
};
use engine_native_memory::cpdx_array::Array;
use engine_native_parts::{ccountry_characters_layout::APPOINTED_ADVISORS, ccountry_leader_layout};
use engine_sites::Rva;
use replay_data::rows::{CountryStabilityLineRow as Line, DynamicModifierRow};
use std::collections::BTreeMap;

const COUNTRY_DYNAMIC: usize = 0xe40;
const CONTAINER: Rva = Rva(0x447a118);
const ENTRY: Rva = Rva(0x447a290);
const DEFINITION: Rva = Rva(0x447a0b8);
const MODIFIER: Rva = Rva(0x447a178);
pub(in crate::native::game::politics) const STATIC_MODIFIER: Rva = Rva(0x4479ff8);
const STATIC_DATABASE: Rva = Rva(0x45b76b0);
pub(in crate::native::game::politics) const STATIC_NAME: usize = 0x198;
const ATTACHE_SENT: usize = 0x90;
const AT_PEACE: usize = 0x380;
const AT_WAR: usize = 0x388;
const PRIDE_SUNK: usize = 0xc0;
const PRIDE_SUNK_ACTIVE: usize = 0x270;
const IDEA_MODIFIER: usize = 0x60;
const LEADER_MODIFIER: usize = 0x68;
const IDEOLOGY_GROUP_MODIFIER: usize = 0x480;
const ADVISOR_MODIFIER: usize = 0x190;
const DYNAMIC_CONSTANT: usize = 0xf8;
const DYNAMIC_VALUE_ROWS: usize = 0x1a8;
const DYNAMIC_VALUE_STRIDE: usize = 0xd8;

#[derive(Default)]
pub(super) struct Dynamic {
    pub(super) rows: Vec<DynamicModifierRow>,
    definitions: Vec<usize>,
}

struct Modifier {
    entries: Vec<(u32, i64)>,
    text: Vec<u8>,
}

struct Candidate {
    modifier: Modifier,
    identity: Line,
}

impl Candidate {
    fn matches(&self, child: &Modifier) -> bool {
        (self.identity.kind == Line::IDEA || self.modifier.text == child.text)
            && self.modifier.entries == child.entries
    }
}

impl Game {
    pub(super) fn country_dynamic_modifiers(&self, countries: &[Country]) -> Result<Dynamic> {
        let mut data = Dynamic::default();
        for country in countries {
            let container = country.pointer + COUNTRY_DYNAMIC;
            self.check(
                container,
                CONTAINER,
                "native dynamic modifier container type mismatch",
            )?;
            if self.pointer(container, container::COUNTRY)? != country.pointer {
                return Err("native dynamic modifiers belong to another country");
            }
            let entries = self.array(container, container::ENTRIES, entry::STRIDE)?;
            for ordinal in 0..entries.count {
                let address = entries
                    .element(ordinal, entry::STRIDE)
                    .ok_or("invalid native dynamic modifier entry")?;
                let body = Block::<{ entry::STRIDE }>::read(self, address)?;
                let enabled = body.field::<u8>(entry::ENABLED)?;
                if body.pointer(0)? != self.site(ENTRY)? || enabled > 1 {
                    return Err("invalid native dynamic modifier type or flag");
                }
                let definition = body.pointer(entry::DEFINITION)?;
                self.check(
                    definition,
                    DEFINITION,
                    "native dynamic modifier definition type mismatch",
                )?;
                let token = self.text(definition + cdynamic_modifier::ID)?;
                let array = Array::from_header(body.field(entry::VALUES)?, entry::VALUE_STRIDE)
                    .ok_or("invalid native dynamic modifier values")?;
                let defined = self.array(definition, DYNAMIC_VALUE_ROWS, DYNAMIC_VALUE_STRIDE)?;
                if token.is_empty() || array.count != defined.count {
                    return Err("native dynamic modifier does not match its definition");
                }
                let mut values = engine_allocation::filled(array.count as usize, 0_i64)
                    .map_err(|_| "cannot allocate native dynamic modifier values")?;
                if !entry::copy_values(self, array, &mut values) {
                    return Err("unreadable native dynamic modifier values");
                }
                data.definitions.push(definition);
                data.rows.push(DynamicModifierRow {
                    country: country.id,
                    ordinal,
                    scope_country: body.field(entry::SCOPE_COUNTRY)?,
                    scope_state: body.field(entry::SCOPE_STATE)?,
                    days_remaining: body.field(entry::DAYS_REMAINING)?,
                    enabled,
                    token,
                    values,
                });
            }
        }
        Ok(data)
    }

    pub(super) fn stability_lines(
        &self,
        countries: &[CountrySources],
        dynamic: &Dynamic,
    ) -> Result<TableRows> {
        let mut rows = Vec::new();
        let database = self.pointer(self.site(STATIC_DATABASE)?, 0)?;
        for source in countries {
            let mut children = Vec::new();
            for (line, &pointer) in source.children.iter().enumerate() {
                let child = self.stability_modifier(pointer, MODIFIER)?;
                if child.entries.iter().any(|(key, _)| TRACKED.contains(key)) {
                    children.push((line as u32, child));
                }
            }
            if children.is_empty() {
                continue;
            }
            let candidates = self.stability_candidates(source, database, dynamic)?;
            pair(source.country.id, &children, &candidates, &mut rows);
        }
        Ok(TableRows::CountryStabilityLines(rows))
    }

    fn stability_modifier(&self, pointer: usize, class: Rva) -> Result<Modifier> {
        self.check(pointer, class, "native stability modifier type mismatch")?;
        let mut entries = Vec::new();
        modifier_accumulator::entries_at(
            self,
            pointer + cmodifier::ACCUMULATOR,
            &mut |key, value| {
                if value != 0 {
                    entries.push((key, value));
                }
            },
        )?;
        let text = self.text(pointer + cmodifier::DISPLAY_NAME)?;
        Ok(Modifier { entries, text })
    }

    fn stability_candidates(
        &self,
        source: &CountrySources,
        database: usize,
        dynamic: &Dynamic,
    ) -> Result<Vec<Candidate>> {
        let mut candidates = Vec::new();
        for idea in self.pointers(source.status, status::IDEAS)? {
            candidates.push(Candidate {
                modifier: self.stability_modifier(idea + IDEA_MODIFIER, STATIC_MODIFIER)?,
                identity: Line {
                    kind: Line::IDEA,
                    identity: self.idea(idea)?,
                    ..Default::default()
                },
            });
        }
        let leaders = self.array(source.party, party::COUNTRY_LEADERS, 8)?;
        if leaders.count > 0 {
            let leader = self.pointer(leaders.data, 0)?;
            self.check(
                leader,
                LEADER,
                "native stability country leader type mismatch",
            )?;
            let character =
                self.character_id(self.pointer(leader, ccountry_leader_layout::CHARACTER)?)?;
            candidates.push(Candidate {
                modifier: self.stability_modifier(leader + LEADER_MODIFIER, MODIFIER)?,
                identity: Line {
                    kind: Line::COUNTRY_LEADER,
                    identity_id: character,
                    ..Default::default()
                },
            });
        }
        let group = self.pointer(source.party, party::IDEOLOGY_GROUP)?;
        self.check(
            group,
            IDEOLOGY_GROUP,
            "native stability ideology group type mismatch",
        )?;
        candidates.push(Candidate {
            modifier: self.stability_modifier(group + IDEOLOGY_GROUP_MODIFIER, MODIFIER)?,
            identity: Line {
                kind: Line::IDEOLOGY,
                identity: self.text(group + cideology_group::TOKEN)?,
                ..Default::default()
            },
        });
        let country = source.country.pointer;
        let roster = self.pointer(country, COUNTRY_ROSTER)?;
        if roster != 0 {
            self.check(
                roster,
                COUNTRY_CHARACTERS,
                "native stability country character type mismatch",
            )?;
            if self.pointer(roster, ccountry::rosters::OWNER)? != country {
                return Err("native stability advisor list owner mismatch");
            }
            for role in self.pointers(roster, APPOINTED_ADVISORS)? {
                let (identity_id, identity) = self.advisor_identity(role)?;
                candidates.push(Candidate {
                    modifier: self.stability_modifier(role + ADVISOR_MODIFIER, MODIFIER)?,
                    identity: Line {
                        kind: Line::ADVISOR,
                        identity,
                        identity_id,
                        ..Default::default()
                    },
                });
            }
        }
        let pride_sunk = self
            .field::<u8>(country, PRIDE_SUNK_ACTIVE)
            .is_ok_and(|flag| flag != 0);
        for (offset, active) in [
            (ATTACHE_SENT, source.wars.attache),
            (AT_PEACE, !source.wars.has_enemies),
            (AT_WAR, source.wars.has_enemies),
            (PRIDE_SUNK, pride_sunk),
        ] {
            if !active {
                continue;
            }
            let pointer = self.pointer(database, offset)?;
            if pointer != 0 {
                candidates.push(Candidate {
                    modifier: self.stability_modifier(pointer, STATIC_MODIFIER)?,
                    identity: Line {
                        kind: Line::STATIC,
                        identity: self.text(pointer + STATIC_NAME)?,
                        ..Default::default()
                    },
                });
            }
        }
        for (row, &definition) in dynamic.rows.iter().zip(&dynamic.definitions) {
            if row.country != source.country.id || row.enabled == 0 {
                continue;
            }
            let identity = Line {
                kind: Line::DYNAMIC_MODIFIER,
                identity: row.token.clone(),
                identity_id: row.scope_country,
                secondary: i64::from(row.scope_state),
                ..Default::default()
            };
            let modifier = self.stability_modifier(definition + DYNAMIC_CONSTANT, MODIFIER)?;
            let text = modifier.text.clone();
            candidates.push(Candidate {
                modifier,
                identity: identity.clone(),
            });
            let definitions = self.array(definition, DYNAMIC_VALUE_ROWS, DYNAMIC_VALUE_STRIDE)?;
            let mut values = BTreeMap::new();
            for (index, &value) in row.values.iter().enumerate() {
                if value == 0 {
                    continue;
                }
                let address = definitions
                    .element(index as u32, DYNAMIC_VALUE_STRIDE)
                    .ok_or("native dynamic modifier key outside definition")?;
                let key = u32::try_from(self.field::<i32>(address, 0)?)
                    .map_err(|_| "negative native dynamic modifier key")?;
                let total = values.entry(key).or_insert(0_i64);
                *total = total.wrapping_add(value);
            }
            let entries = values
                .into_iter()
                .filter(|&(_, value)| value != 0)
                .collect();
            candidates.push(Candidate {
                modifier: Modifier { entries, text },
                identity: Line {
                    kind: Line::DYNAMIC_MODIFIER_VALUES,
                    ..identity
                },
            });
        }
        Ok(candidates)
    }
}

fn pair(
    country: u32,
    children: &[(u32, Modifier)],
    candidates: &[Candidate],
    rows: &mut Vec<Line>,
) {
    let mut matches = Vec::with_capacity(children.len());
    let mut next = 0;
    for (_, child) in children {
        let found = candidates[next..]
            .iter()
            .position(|candidate| candidate.matches(child))
            .map(|index| next + index);
        if let Some(index) = found {
            next = index + 1;
        }
        matches.push(found);
    }
    let mut limit = candidates.len();
    for ((_, child), found) in children.iter().zip(&mut matches).rev() {
        let reverse = candidates[..limit]
            .iter()
            .rposition(|candidate| candidate.matches(child));
        if let Some(index) = reverse {
            limit = index;
        }
        if reverse != *found {
            *found = None;
        }
    }
    for ((line, child), found) in children.iter().zip(matches) {
        let identity = match found {
            Some(index) => candidates[index].identity.clone(),
            None => Line {
                kind: Line::UNPAIRED,
                text: child.text.clone(),
                ..Default::default()
            },
        };
        for &(key, value) in &child.entries {
            if TRACKED.contains(&key) {
                rows.push(Line {
                    country,
                    line: *line,
                    key,
                    value,
                    ..identity.clone()
                });
            }
        }
    }
}
