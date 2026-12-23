use dashboard_effects::ScriptedEffects;
use dashboard_text::triggers::{
    Combat, Eval, Evaluator, Scope, Scopes, World, compare, shown, trigger_boolean,
};
use content_reader_script::{trigger_grammar::effect_slot, scripted_trigger_grammar::ScriptedTriggers, trigger_keys::{CountTriggerNames, TriggerNames}, sub_units::SubUnits};
use content_reader_military::leader_traits::LeaderTraits;
use content_reader_parser::parser::{Item, Operator, c_string};
use content_reader_key_names::unit_leader::Traits;
use content_reader_localisation::{localisation::Argument, localisation::Localisation};
use replay_data::{
    rows::LandCombatDetailsRow, rows::LandCombatDivisionRow, rows::LexicalTokenRow, rows::tables,
};
use replay_frame::frame::DecodedFrame;
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    sync::Arc,
};
use viewer_engagements::engagement_progress::sides as engagement_progress_sides;
use super::content::Content as StaticContent;
use viewer_foundation::perspective::Vision;
use dashboard_text::table_access::rows;
use {
    super::{
        Selection, Values,
        binding::{Bindings, hide, sprite, text},
    },
    viewer_foundation::tooltip_text::{TextIcons, builtin, token},
};

mod entry_tooltips;

#[derive(Debug, Default)]
pub(super) struct Menu {
    pub values: Values,
    pub entries: Vec<Values>,
}

#[derive(Debug)]
struct Definition {
    active: bool,
    attacker: bool,
    items: Vec<Item>,
    phase: i32,
    display_phase: i32,
    effects: [i64; 6],
    picture: Result<String, String>,
}

impl Definition {
    fn blocks(&self, key: &str) -> Vec<Item> {
        self.items
            .iter()
            .filter(|item| item.keyword_is(key))
            .filter_map(|item| item.value.items())
            .flatten()
            .cloned()
            .collect()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Effects {
    pub width: i64,
    pub movement: i64,
    pub attacker: i64,
    pub attacker_org: i64,
    pub defender: i64,
    pub defender_org: i64,
}

#[derive(Debug)]
struct RegistryEntry {
    id: i32,
    token: Vec<u8>,
    definition: Result<Definition, String>,
}

#[derive(Default)]
struct Candidate {
    tactic_id: i32,
    unlock_id: u32,
    token: Vec<u8>,
}

#[derive(Debug, Default)]
pub struct Content {
    phases: Vec<Vec<u8>>,
    registry: Vec<RegistryEntry>,
    leader_traits: Traits,
    country_leader_traits: Option<Result<Arc<LeaderTraits>, String>>,
    sub_units: SubUnits,
    sub_units_unreadable: Option<String>,
    registry_unsettled: Option<String>,
    names: TriggerNames,
    warnings: Vec<String>,
}

fn field<'a>(items: &'a [Item], name: &str) -> Option<&'a Item> {
    items.iter().rev().find(|item| item.keyword_is(name))
}

impl Content {
    pub(super) fn warnings(&self) -> &[String] {
        &self.warnings
    }

    pub(super) fn set_count_names(&mut self, counts: CountTriggerNames) {
        self.names.counts = Some(counts);
    }

    pub fn trigger_names(&self) -> TriggerNames {
        self.names.clone()
    }

    pub(super) fn trait_names(&self) -> &Traits {
        &self.leader_traits
    }

    pub(super) fn from_database(database: content_reader_military::combat_tactics::Database) -> Self {
        let content_reader_military::combat_tactics::Database {
            phases,
            tactics,
            unsupported,
            logged,
        } = database;
        let registry_unsettled = unsupported.first().cloned();
        let mut warnings: Vec<String> = unsupported
            .into_iter()
            .map(|reason| format!("Combat tactics: {reason}."))
            .chain(
                logged
                    .into_iter()
                    .map(|reason| format!("Combat tactics content error: {reason}.")),
            )
            .collect();
        let registry = tactics
            .into_iter()
            .map(|tactic| {
                let definition = definition(&tactic, &mut warnings);
                RegistryEntry {
                    id: tactic.id,
                    token: tactic.token,
                    definition,
                }
            })
            .collect();
        Self {
            phases,
            registry,
            registry_unsettled,
            warnings,
            ..Self::default()
        }
    }

    pub(super) fn with_country_leader_traits(
        mut self,
        traits: Result<Arc<LeaderTraits>, String>,
    ) -> Self {
        self.country_leader_traits = Some(traits);
        self
    }

    fn character_traits(&self) -> Result<(&Traits, &LeaderTraits), &str> {
        match &self.country_leader_traits {
            None => Err("the country-leader traits are not loaded"),
            Some(Err(why)) => Err(why),
            Some(Ok(traits)) => Ok((&self.leader_traits, traits)),
        }
    }

    pub fn trait_databases(&self) -> Option<(Traits, Result<Arc<LeaderTraits>, String>)> {
        self.country_leader_traits
            .as_ref()
            .map(|traits| (self.leader_traits.clone(), traits.clone()))
    }

    pub(super) fn with_inventories(
        mut self,
        leader_traits: Traits,
        sub_units: Result<&SubUnits, &String>,
        mut scripted: ScriptedTriggers,
    ) -> Self {
        scripted = map_content::loader::resolved_scripted(&self.phases, scripted);
        self.warnings.extend(
            scripted
                .logged
                .iter()
                .map(|reason| format!("Combat tactics: triggers: {reason}.")),
        );
        self.names.scripted = scripted;
        self.warnings.extend(
            leader_traits
                .unsupported
                .iter()
                .map(|reason| format!("Combat tactics: has_trait: {reason}.")),
        );
        self.leader_traits = leader_traits;
        match sub_units {
            Ok(sub_units) => self.sub_units = sub_units.clone(),
            Err(reason) => self.sub_units_unreadable = Some(reason.clone()),
        }
        self
    }

    fn entry(&self, id: i32, token: &[u8]) -> Evaluation<&Definition> {
        let name = String::from_utf8_lossy(token);
        let index = usize::try_from(id)
            .ok()
            .and_then(|id| id.checked_sub(1))
            .ok_or_else(|| {
                format!("recorded tactic {name}'s id {id} is not a content tactic id")
            })?;
        let entry = self.registry.get(index).ok_or_else(|| match &self.registry_unsettled {
            Some(reason) => format!(
                "recorded tactic {name}'s id {id} is past the {} combat tactics read before {reason}",
                self.registry.len()
            ),
            None => format!(
                "recorded tactic {name}'s id {id} is past the content's {} combat tactics",
                self.registry.len()
            ),
        })?;
        if entry.id != id || entry.token != token {
            return Err(format!(
                "recorded tactic id {id} is {name}, but the content's tactic {id} is {}",
                String::from_utf8_lossy(&entry.token)
            ));
        }
        entry.definition.as_ref().map_err(Clone::clone)
    }

    fn definition(&self, candidate: &Candidate) -> Evaluation<&Definition> {
        self.entry(candidate.tactic_id, &candidate.token)
    }

    fn named_id(&self, name: &[u8]) -> Evaluation<i32> {
        if let Some(why) = &self.registry_unsettled {
            return Err(format!("the tactic name registry is incomplete: {why}"));
        }
        Ok(self
            .registry
            .iter()
            .rev()
            .find(|entry| entry.token == name)
            .map_or(0, |entry| entry.id))
    }

    pub(super) fn picture(&self, id: i32, token: &[u8]) -> Evaluation<&str> {
        let definition = self.entry(id, token)?;
        definition.picture.as_deref().map_err(Clone::clone)
    }

    pub(super) fn refusals(&self) -> impl Iterator<Item = &str> {
        self.registry
            .iter()
            .filter_map(|entry| match &entry.definition {
                Err(why) => Some(why.as_str()),
                Ok(definition) => definition.picture.as_ref().err().map(String::as_str),
            })
    }

    pub(super) fn pictures(&self) -> impl Iterator<Item = (&str, String)> {
        self.registry.iter().filter_map(|entry| {
            let key = entry.definition.as_ref().ok()?.picture.as_deref().ok()?;
            let name = key.strip_prefix(PICTURE_PREFIX)?;
            Some((key, format!("gfx/interface/landcombat/tactics/{name}.dds")))
        })
    }

    pub(super) fn effects(&self, id: i32, token: &[u8]) -> Result<Effects, String> {
        let definition = self.entry(id, token)?;
        let [
            width,
            movement,
            attacker,
            attacker_org,
            defender,
            defender_org,
        ] = definition.effects;
        Ok(Effects {
            width,
            movement,
            attacker,
            attacker_org,
            defender,
            defender_org,
        })
    }
}

const PICTURE_PREFIX: &str = "combat_tactic:";

pub(crate) const NULL_PICTURE: &str = PICTURE_PREFIX;

fn definition(
    tactic: &content_reader_military::combat_tactics::Tactic,
    warnings: &mut Vec<String>,
) -> Result<Definition, String> {
    let name = String::from_utf8_lossy(&tactic.token);
    if let Some(reason) = &tactic.unproven {
        return Err(format!(
            "tactic {name}'s ID or fields cannot be read as the game reads them: {reason}"
        ));
    }
    let items = &tactic.fields;
    let active = field_boolean(&name, items, "active", true, warnings);
    let attacker = field_boolean(&name, items, "is_attacker", false, warnings);
    let picture = match field(items, "picture").map(|item| &item.value) {
        None => Err(format!("tactic {name} has no picture field")),
        Some(value) => match (value.scalar(), value.c_str()) {
            (Some(_), Ok(picture)) => Ok(format!("{PICTURE_PREFIX}{picture}")),
            (Some(_), Err(_)) => Err(format!(
                "tactic {name}'s picture {} is not UTF-8 before its first NUL, so its texture path cannot be formed",
                shown(value)
            )),
            (None, _) => Err(format!("tactic {name}'s picture is not a value")),
        },
    };
    Ok(Definition {
        active,
        attacker,
        items: items.clone(),
        phase: tactic.phase,
        display_phase: tactic.display_phase,
        effects: tactic.effects,
        picture,
    })
}

fn field_boolean(
    tactic: &str,
    items: &[Item],
    key: &str,
    default: bool,
    warnings: &mut Vec<String>,
) -> bool {
    let mut state = default;
    for item in items.iter().filter(|item| item.keyword_is(key)) {
        match item.value.scalar().and_then(content_reader_parser::parser::read_bool) {
            Some(value) => state = value,
            _ => warnings.push(format!(
                "Combat tactics: tactic {tactic}'s {key} = {} is not exactly yes or no; the game logs an error and keeps {}.",
                shown(&item.value),
                if state { "yes" } else { "no" }
            )),
        }
    }
    state
}

const NULL_TACTIC_NAME: &[u8] = b"nullCombatTactic";

fn candidates(content: &Content, lexical: &[LexicalTokenRow]) -> Evaluation<Vec<Candidate>> {
    content
        .registry
        .iter()
        .enumerate()
        .map(|(ordinal, entry)| {
            let name = String::from_utf8_lossy(&entry.token);
            let id = i32::try_from(ordinal + 1).map_err(|_| {
                format!("tactic {name} is at registry position {ordinal}, beyond the native ID range")
            })?;
            if entry.id != id {
                return Err(format!(
                    "tactic {name} has ID {} at registry position {id}",
                    entry.id
                ));
            }
            let mut matches = lexical
                .iter()
                .filter(|row| row.literal.eq_ignore_ascii_case(&entry.token));
            let token = matches.next().ok_or_else(|| {
                format!("native unlock token for tactic {name} is absent from the lexical dictionary")
            })?;
            if token.token == 0 {
                return Err(format!(
                    "native unlock token for tactic {name} is the invalid token 0"
                ));
            }
            if let Some(other) = matches.next() {
                return Err(format!(
                    "native unlock token for tactic {name} is ambiguous: tokens {} and {} both spell it",
                    token.token, other.token
                ));
            }
            Ok(Candidate {
                tactic_id: id,
                unlock_id: token.token,
                token: entry.token.clone(),
            })
        })
        .collect()
}

type Evaluation<T> = Result<T, String>;

struct Context<'a> {
    detail: &'a LandCombatDetailsRow,
    marker_flags: Option<[u32; 2]>,
    candidates: &'a [Candidate],
    side: usize,
    content: &'a Content,
    preference_factors: Result<[i64; 3], String>,
    terrain: Result<[i64; 2], String>,
    terrains: Vec<&'a [u8]>,
    aliases: &'a BTreeMap<u32, u32>,
    links: Result<(), String>,
    countries: Result<(), String>,
    first_countries: [Option<u32>; 2],
    country_unlocks: BTreeMap<u32, &'a [u32]>,
    country_tags: BTreeMap<&'a [u8], u32>,
    divisions: BTreeMap<(u8, u64), &'a LandCombatDivisionRow>,
    values: BTreeMap<(u8, u64), replay_data::rows::LandCombatMemberValues>,
    movement_sources: BTreeMap<u64, u32>,
    participants: &'a [u64],
    tokens: BTreeMap<u32, &'a [u8]>,
    tokens_complete: Result<(), String>,
    province_vp: Option<i32>,
    world: World<'a>,
}

impl Context<'_> {
    fn preference_factor(&self, position: usize) -> Evaluation<i64> {
        self.preference_factors
            .as_ref()
            .map(|factors| factors[position])
            .map_err(|why| format!("the preferred-tactic weight defines are unavailable: {why}"))
    }

    fn country_slot(&self) -> Evaluation<u32> {
        let raw = self.first_countries[self.side].ok_or_else(|| {
            format!(
                "the {} has no first primary country in LandCombatSides",
                side_name(self.side)
            )
        })?;
        self.canonical(raw).map_err(|why| {
            format!(
                "the {}'s first primary country: {why}",
                side_name(self.side)
            )
        })
    }

    fn canonical(&self, link: u32) -> Evaluation<u32> {
        self.aliases
            .get(&link)
            .copied()
            .ok_or_else(|| match &self.links {
                Ok(()) => format!("country link {link} has no CountryLinks row"),
                Err(why) => format!("country link {link} has no CountryLinks row, and {why}"),
            })
    }

    fn division(&self, unit: u64) -> Evaluation<&LandCombatDivisionRow> {
        self.divisions
            .get(&(self.side as u8, unit))
            .copied()
            .ok_or_else(|| {
                format!(
                    "{} division {unit} has no LandCombatDivisions row",
                    side_name(self.side)
                )
            })
    }

    fn token_ids(&self, text: &[u8]) -> Vec<u32> {
        self.tokens
            .iter()
            .filter(|(_, literal)| literal.eq_ignore_ascii_case(text))
            .map(|(id, _)| *id)
            .collect()
    }

    fn unlocked(
        &self,
        candidate: &Candidate,
        definition: &Definition,
        slot: u32,
    ) -> Evaluation<bool> {
        if definition.active {
            return Ok(true);
        }
        let unlocks = self
            .country_unlocks
            .get(&slot)
            .ok_or_else(|| format!("country slot {slot} has no CountryTacticUnlocks row"))?;
        unlocks.iter().try_fold(false, |found, &id| {
            if id == 0 {
                let null = self
                    .tokens
                    .get(&candidate.unlock_id)
                    .is_some_and(|literal| literal.eq_ignore_ascii_case(NULL_TACTIC_NAME));
                return Ok(found || null);
            }
            let unlocked = usize::try_from(id)
                .ok()
                .and_then(|id| id.checked_sub(1))
                .and_then(|ordinal| self.candidates.get(ordinal))
                .filter(|unlocked| unlocked.tactic_id as u32 == id)
                .ok_or_else(|| {
                    format!(
                        "country slot {slot} records unlocked tactic ID {id}, outside the matching tactic registry"
                    )
                })?;
            Ok(found || unlocked.unlock_id == candidate.unlock_id)
        })
    }

    fn has_tactic(
        &self,
        operand: &[u8],
        slot: impl FnOnce() -> Evaluation<u32>,
    ) -> Evaluation<bool> {
        let shown = String::from_utf8_lossy(operand);
        let stored = match self.token_ids(operand).as_slice() {
            [id] => self.tokens[id],
            [] => {
                return Err(match &self.tokens_complete {
                    Ok(()) => format!(
                        "{shown} is not in the recorded lexical dictionary, though the trigger's reader interns it"
                    ),
                    Err(why) => format!(
                        "{shown} is not in the recorded lexical dictionary, which is not the whole dictionary ({why}), so the spelling the trigger looks up is unknown"
                    ),
                });
            }
            [first, second, ..] => {
                return Err(format!(
                    "{shown} is spelled by tokens {first} and {second} in the recorded lexical dictionary, so which the trigger's reader interns is unknown"
                ));
            }
        };
        let id = self.content.named_id(stored)?;
        if id == 0 {
            return Ok(true);
        }
        let candidate = self
            .candidates
            .iter()
            .find(|candidate| candidate.tactic_id == id)
            .ok_or_else(|| {
                format!(
                    "tactic {} has no unlock token",
                    String::from_utf8_lossy(stored)
                )
            })?;
        let definition = self.content.definition(candidate)?;
        if definition.active {
            return Ok(true);
        }
        self.unlocked(candidate, definition, slot()?)
    }

    fn check(&self, items: &[Item]) -> Evaluation<bool> {
        Evaluator::new(&self.world, Some(self))
            .evaluate(items, Scopes::combat())
            .decided()
    }

    fn combat_trigger(
        &self,
        name: &str,
        item: &Item,
        this: Scope,
        evaluator: &Evaluator,
    ) -> Option<Evaluation<bool>> {
        let key = String::from_utf8_lossy(item.key.as_deref().unwrap_or_default()).into_owned();
        let (comparison, value) = (item.operator, &item.value);
        let symbol = String::from_utf8_lossy(comparison.text());
        let fail = |why: &str| format!("trigger {key} {symbol} {}: {why}", shown(value));
        if name == "has_tactic" {
            let country = || match this {
                Scope::Combat => self.country_slot(),
                Scope::Country(slot) => Ok(slot),
                other => Err(format!(
                    "the trigger's scope check passed in a {} scope, which holds no country",
                    evaluator.describe(other)
                )),
            };
            let operand = value
                .scalar()
                .map(c_string)
                .ok_or_else(|| fail("the operand is a block"));
            return Some(
                operand.and_then(|operand| {
                    self.has_tactic(operand, country).map_err(|why| fail(&why))
                }),
            );
        }
        if this != Scope::Combat {
            return None;
        }
        let bytes = value.scalar().unwrap_or_default();
        let operand = || {
            value
                .scalar_str()
                .ok_or_else(|| fail("the operand is not UTF-8"))
        };
        let c_bytes = || {
            value
                .scalar()
                .map(c_string)
                .ok_or_else(|| fail("the operand is a block"))
        };
        let side = &self.detail.sides[self.side];
        let numeric = |actual: i64, fixed| {
            let required = evaluator
                .required(bytes, item.quoted(), fixed, Scopes::combat())
                .map_err(|why| fail(&why))?;
            Ok(compare(actual, required, comparison, fixed))
        };
        let skill = |side: &replay_data::rows::LandCombatSideDetails| {
            if side.commander == 0 {
                0
            } else {
                side.commander_skill
            }
        };
        Some(match name {
            "is_attacker" => trigger_boolean(item)
                .map(|desired| desired == (self.side == 0))
                .map_err(|why| fail(&why)),
            "phase" => {
                operand().and_then(|operand| {
                    operand
                        .parse::<i32>()
                        .map(|phase| phase == self.detail.phase)
                        .map_err(|_| {
                            fail("the operand is not a phase ID resolved from the content")
                        })
                })
            }
            "has_reserves" => trigger_boolean(item)
                .map(|desired| desired != side.reserves.is_empty())
                .map_err(|why| fail(&why)),
            "skill" => numeric(i64::from(skill(side)) * 100_000, false),
            "skill_advantage" => {
                let other = &self.detail.sides[1 - self.side];
                numeric(
                    i64::from(skill(side).wrapping_sub(skill(other))) * 100_000,
                    false,
                )
            }
            "has_trait" => {
                let presentation = &side.presentation;
                if side.commander == 0 || presentation.character_state <= 1 {
                    return Some(Ok(false));
                }
                if presentation.character_state != 2 {
                    return Some(Err(fail(&format!(
                        "the commander's recorded character state {} is not one whose traits the viewer reads",
                        presentation.character_state
                    ))));
                }
                let character = (presentation.character >> 32) as u32;
                evaluator
                    .character_traits(character, bytes, || {
                        Ok((presentation.character_role_leader != 0).then(|| {
                            presentation
                                .role_traits
                                .iter()
                                .map(|entry| entry.definition_ordinal)
                                .collect()
                        }))
                    })
                    .map_err(|why| fail(&why))
            }
            "is_fighting_in_terrain" => {
                let valid = self.detail.stored_terrain_valid != 0;
                let named = self
                    .terrains
                    .iter()
                    .find(|name| !item.quoted() && name.eq_ignore_ascii_case(bytes));
                match named {
                    None => Ok(!valid),
                    Some(name) if !valid || self.detail.stored_terrain_name != *name => Ok(false),
                    Some(name)
                        if self.terrains.iter().filter(|other| *other == name).count() > 1 =>
                    {
                        Err(fail(&format!(
                            "the content defines terrain {} more than once and the recording does not say which the combat holds",
                            String::from_utf8_lossy(name)
                        )))
                    }
                    Some(_) => Ok(true),
                }
            }
            "province_vp" => match self.province_vp {
                None => Err(fail(&format!(
                    "province {} has no Provinces row",
                    self.detail.province
                ))),
                Some(points) => numeric(i64::from(points) * 100_000, true),
            },
            "frontage_full" => self.frontage_full(item).map_err(|why| fail(&why)),
            "hardness" => (|| {
                if comparison == Operator::Equals {
                    return Err(fail(
                        "the game asserts on '=' instead of choosing a reduction",
                    ));
                }
                let greater = comparison == Operator::Greater;
                let mut actual = if greater { 100_000 } else { 0 };
                for unit in self.participants {
                    self.division(*unit).map_err(|why| fail(&why))?;
                    let hardness = self
                        .values
                        .get(&(self.side as u8, *unit))
                        .ok_or_else(|| {
                            fail("a participant's stats are in neither its LandCombatDivisions row nor its division's rows")
                        })?
                        .stat_values[2];
                    actual = if greater {
                        actual.min(hardness)
                    } else {
                        actual.max(hardness)
                    };
                }
                numeric(actual, true)
            })(),
            "has_combat_modifier" if item.quoted() => Err(fail(
                "the operand is quoted, so token 0xF names no combat-modifier keyword; what the trigger then holds is not reproduced",
            )),
            "has_combat_modifier" => operand().and_then(|operand| {
                if operand.eq_ignore_ascii_case("river_crossing") {
                    self.marker_flags
                        .map(|flags| flags[self.side] & (1 << 10) != 0)
                        .ok_or_else(|| {
                            fail("the combat's LandCombatSides marker flags are unavailable")
                        })
                } else {
                    Err(fail(
                        "only the river_crossing combat modifier is reproduced",
                    ))
                }
            }),
            "has_unit_type" => (|| {

                let operand = c_bytes()?;
                for unit in self.participants {
                    let row = self.division(*unit).map_err(|why| fail(&why))?;
                    for term in self.composition(*unit, row).map_err(|why| fail(&why))? {
                        if term.1.eq_ignore_ascii_case(operand) {
                            return Ok(true);
                        }
                    }
                }
                Ok(false)
            })(),
            "has_artillery_ratio" => (|| {
                if let Some(reason) = &self.content.sub_units_unreadable {
                    return Err(fail(&format!(
                        "the content's sub-unit database is unreadable: {reason}"
                    )));
                }
                let (mut total, mut artillery) = (0_i64, 0_i64);
                for unit in self.participants {
                    let row = self.division(*unit).map_err(|why| fail(&why))?;
                    let mut count = 0_i64;
                    for (units, name) in self.composition(*unit, row).map_err(|why| fail(&why))? {
                        count += units;
                        if self
                            .content
                            .sub_units
                            .artillery(name)
                            .map_err(|why| fail(&why))?
                        {
                            artillery = artillery.wrapping_add(units);
                        }
                    }
                    if count > i64::from(i16::MAX) {
                        return Err(fail(&format!(
                            "division {unit} holds {count} sub-units, beyond the proved signed16 grid-count bound"
                        )));
                    }
                    total = total.wrapping_add(count);
                }
                numeric(
                    if total == 0 {
                        0
                    } else {
                        artillery
                            .wrapping_mul(100_000)
                            .checked_div(total)
                            .ok_or_else(|| fail("the game's artillery ratio division traps"))?
                    },
                    true,
                )
            })(),
            _ => return None,
        })
    }

    fn frontage_full(&self, item: &Item) -> Evaluation<bool> {
        let side = &self.detail.sides[self.side];
        let committed = &self.detail.sides[0].committed;
        let directions = super::land_details::direction_count(
            committed,
            &self.divisions,
            self.detail.province,
            &self.movement_sources,
        )
        .map_err(|reason| format!("the attacker's directions are unavailable: {reason}"))?;
        let mut used = 0_i64;
        for unit in &side.committed {
            let row = self.division(*unit)?;
            let width = super::land_details::division_width(row)
                .ok_or_else(|| format!("division {unit}'s width modifiers are unavailable"))?;
            used = used.wrapping_add(width);
        }
        let terrain = self.terrain.as_ref().map_err(Clone::clone)?;
        let full = super::land_details::total_width(self.detail, *terrain, directions)
            .wrapping_sub(used)
            <= 0;
        trigger_boolean(item)
            .map(|desired| desired == full)
            .map_err(|why| why.to_string())
    }

    fn category_share(&self, mask: u64) -> Result<i64, String> {
        let mut matching = 0_i32;
        for unit in self.participants {
            let row = self.division(*unit)?;
            if row.categories & mask != 0 {
                matching = matching.wrapping_add(1);
            }
        }
        let units = self.participants.len() as i32;
        if units == 0 {
            return Ok(0);
        }
        let (matching, units) = (i64::from(matching), i64::from(units));
        Ok(
            if units * 100_000 != 0 && -0x7fff_ffff_ffff_ffff < matching * 100_000 {
                matching * 10_000_000_000 / (units * 100_000)
            } else {
                0xffff_ffff
            },
        )
    }

    fn composition(&self, unit: u64, row: &LandCombatDivisionRow) -> Evaluation<Vec<(i64, &[u8])>> {
        if row.context.template == 0 {
            return Ok(Vec::new());
        }
        if row.width_terms.is_empty() {
            return Err(format!(
                "division {unit}'s template has no verified composition aggregate"
            ));
        }
        row.width_terms
            .iter()
            .map(|term| {
                if term.count <= 0 {
                    return Err(format!(
                        "division {unit}'s template records {} of sub-unit token {}, not a positive count",
                        term.count, term.subunit
                    ));
                }
                let name = self.tokens.get(&term.subunit).ok_or_else(|| {
                    format!(
                        "sub-unit token {} of division {unit} is not in the lexical dictionary",
                        term.subunit
                    )
                })?;
                Ok((i64::from(term.count), *name))
            })
            .collect()
    }

    fn weight(&self, candidate: &Candidate, definition: &Definition) -> Evaluation<i64> {
        let slot = self.country_slot()?;
        if !self.unlocked(candidate, definition, slot)? {
            return Ok(0);
        }
        if !self.check(&definition.blocks("trigger"))? {
            return Ok(0);
        }
        let mut weight = Evaluator::new(&self.world, Some(self))
            .mean_time_to_happen("base weight", &definition.blocks("base"), Scopes::combat())
            .map_err(|why| why.to_string())?;
        let inputs = &self.detail.tactic_inputs;
        for preference in 0..3 {
            if inputs.preferred_tactic_ids[self.side][preference] != candidate.tactic_id {
                continue;
            }
            let factor = self.preferred_weight_factor(preference)?;
            weight = weight.wrapping_mul(100_000_i64.wrapping_add(factor)) / 100_000;
        }
        Ok(weight)
    }

    fn preferred_weight_factor(&self, preference: usize) -> Evaluation<i64> {
        let factor = self.preference_factor(preference)?;
        if preference != 0 {
            return Ok(factor);
        }
        let inputs = &self.detail.tactic_inputs;
        if inputs.country_weight_present[self.side] == 0 {
            return Err(format!(
                "the {}'s preferred country tactic modifier is not recorded",
                side_name(self.side)
            ));
        }
        let recorded = &inputs.country_weights[self.side];
        Ok(
            factor.wrapping_add(if recorded.accumulator_entry_present == 0 {
                0
            } else {
                recorded.accumulator_raw
            }),
        )
    }
}

impl Combat for Context<'_> {
    fn country(&self) -> Result<u32, dashboard_text::triggers::Failure> {
        self.country_slot().map_err(Into::into)
    }

    fn trigger(&self, name: &str, item: &Item, this: Scope, evaluator: &Evaluator) -> Option<Eval> {
        self.combat_trigger(name, item, this, evaluator)
            .map(|value| match value {
                Ok(value) => Eval::from_bool(value),
                Err(why) => Eval::unknown(why),
            })
    }

    fn category_share(&self, mask: u64) -> Result<i64, dashboard_text::triggers::Failure> {
        Context::category_share(self, mask).map_err(Into::into)
    }
}

fn side_name(side: usize) -> &'static str {
    if side == 0 { "attacker" } else { "defender" }
}

fn normalized_chances(weights: &[Option<i64>]) -> Vec<Option<i64>> {
    let total = weights.iter().try_fold(0_i64, |sum, weight| {
        Some(sum.wrapping_add((*weight)?.max(0)))
    });
    weights
        .iter()
        .map(|weight| match (weight, total) {
            (Some(0), _) => Some(0),
            (Some(weight), Some(total)) => Some(
                if (*weight as u64).wrapping_add(0x7fff_ffff_ffff_fffe) >= 0xffff_ffff_ffff_fffd {
                    0xffff_ffff
                } else {
                    weight.wrapping_mul(100_000) / if total > 0 { total } else { 100_000 }
                },
            ),
            _ => None,
        })
        .collect()
}

pub(super) fn viewing_side(
    primary: &[u32],
    side: &str,
    aliases: &BTreeMap<u32, u32>,
    viewing_slot: u32,
) -> Evaluation<usize> {
    let mut member = false;
    let mut unresolved = None;
    for raw in primary {
        match aliases.get(raw) {
            Some(slot) => member |= *slot == viewing_slot,
            None => unresolved = unresolved.or(Some(*raw)),
        }
    }
    match (member, unresolved) {
        (true, _) => Ok(0),
        (false, Some(raw)) => Err(format!(
            "the viewing country's combat side is unavailable: {side} primary country {raw} has no CountryLinks row"
        )),
        (false, None) => Ok(1),
    }
}

fn localize_named(
    icons: &dyn TextIcons,
    loc: &Localisation,
    key: &str,
    argument: &str,
    name: &[u8],
) -> Evaluation<String> {
    let name = token(icons, loc, name)?;
    builtin(icons, loc, key, &[(argument, Argument::Text(&name))])
}

pub(super) fn bind(
    out: &mut Bindings,
    static_content: &StaticContent,
    frame: &DecodedFrame,
    selection: Selection,
    vision: &Vision,
    nato: bool,
) -> io::Result<()> {
    let Selection::Land(id) = selection else {
        return Ok(());
    };
    let details = rows::<tables::LandCombatDetails>(frame)?;
    let Some(detail) = details.rows().iter().find(|row| row.combat == id) else {
        out.warnings.push(format!(
            "Possible tactics: land combat {id} has no LandCombatDetails row at hour {}; the list stays empty.",
            frame.hour
        ));
        return Ok(());
    };
    let sides = engagement_progress_sides(frame)?;
    let country_sets = sides.get(&id).copied();
    let marker_flags = country_sets.map(|row| row.flags);
    let combats = rows::<tables::LandCombats>(frame)?;
    let Some(combat) = combats.rows().iter().find(|row| row.id == id) else {
        out.warnings.push(format!(
            "Possible tactics: land combat {id} has no LandCombats row at hour {}; the list stays empty.",
            frame.hour
        ));
        return Ok(());
    };
    let links = rows::<tables::CountryLinks>(frame)?;
    let aliases: BTreeMap<_, _> = links
        .rows()
        .iter()
        .map(|row| (row.id, row.canonical_slot))
        .collect();
    let whole = |table: &str, error: io::Result<()>| {
        error.map_err(|error| format!("{table} is not complete this hour: {error}"))
    };
    let first_countries = country_sets.map_or([None, None], |sets| {
        [
            sets.attacker_primary.first().copied(),
            sets.defender_primary.first().copied(),
        ]
    });
    let mut unavailable = BTreeSet::new();
    let selected_side = country_sets
        .ok_or_else(|| {
            format!("the viewing country's combat side is unavailable: combat {id} has no LandCombatSides row")
        })
        .and_then(|sets| viewing_side(&sets.attacker_primary, "attacker", &aliases, vision.ours()));
    let side_known = selected_side.is_ok();
    let side = match selected_side {
        Ok(side) => side,
        Err(reason) => {
            unavailable.insert(reason);
            1
        }
    };
    let tokens = rows::<tables::LexicalTokens>(frame)?;
    let content = &static_content.assets.tactics;
    let candidates = match candidates(content, tokens.rows()) {
        Ok(candidates) => candidates,
        Err(reason) => {
            unavailable.insert(reason);
            Vec::new()
        }
    };
    let unlock_rows = rows::<tables::CountryTacticUnlocks>(frame)?;
    let mut country_unlocks = BTreeMap::new();
    for row in unlock_rows.rows() {
        match aliases.get(&row.country) {
            Some(&slot) => {
                country_unlocks.insert(slot, row.unlocked_tactic_ids.as_slice());
            }
            None => {
                unavailable.insert(format!(
                    "the tactic unlocks recorded for country {} cannot be placed: it has no CountryLinks row",
                    row.country
                ));
            }
        }
    }
    let terrain = match static_content.terrain.combat_terrain.get(&detail.province) {
        None => Err(format!(
            "province {} has no terrain category in the map definitions",
            detail.province
        )),
        Some(terrain) => match static_content.terrain.combat_widths(terrain) {
            None => Err(format!(
                "terrain {terrain} of province {} has no combat widths in the content",
                detail.province
            )),
            Some(widths) => Ok(*widths),
        },
    };
    let division_rows = rows::<tables::LandCombatDivisions>(frame)?;
    let combat_members = viewer_engagements::land_combat_math::combat_rows(division_rows.rows(), id);
    let member_values = viewer_engagements::land_combat_math::member_values(frame, combat_members)?;
    let context = Context {
        detail,
        marker_flags,
        candidates: &candidates,
        side,
        content,
        preference_factors: static_content
            .assets
            .land_defines
            .as_ref()
            .map(|defines| defines.preference_factors)
            .map_err(Clone::clone),
        terrain,
        terrains: static_content
            .terrain
            .terrain_widths
            .iter()
            .map(|(name, _)| name.as_slice())
            .collect(),
        aliases: &aliases,
        links: whole(
            "CountryLinks",
            frame.complete::<tables::CountryLinks>().map(|_| ()),
        ),
        countries: whole(
            "Countries",
            frame.complete::<tables::Countries>().map(|_| ()),
        ),
        first_countries,
        country_unlocks,
        country_tags: rows::<tables::Countries>(frame)?
            .rows()
            .iter()
            .map(|row| (row.tag.as_slice(), row.canonical_slot))
            .collect(),
        divisions: combat_members
            .iter()
            .map(|row| ((row.side, row.division), row))
            .collect(),
        values: combat_members
            .iter()
            .zip(member_values)
            .filter_map(|(row, values)| Some(((row.side, row.division), values?)))
            .collect(),
        movement_sources: rows::<tables::DivisionMovement>(frame)?
            .rows()
            .iter()
            .map(|row| (row.division, row.source))
            .collect(),
        participants: if side == 0 {
            &combat.attackers
        } else {
            &combat.defenders
        },
        tokens: tokens
            .rows()
            .iter()
            .map(|row| (row.token, row.literal.as_slice()))
            .collect(),
        tokens_complete: whole(
            "LexicalTokens",
            frame.complete::<tables::LexicalTokens>().map(|_| ()),
        ),
        province_vp: rows::<tables::Provinces>(frame)?
            .rows()
            .iter()
            .find(|row| row.id == detail.province)
            .map(|row| row.victory_points),
        world: World::read(
            frame,
            dashboard_text::triggers::ContentFacts {
                character_traits: content.character_traits(),
                ..static_content.trigger_content.facts()
            },
        ),
    };
    let mut weights = Vec::with_capacity(candidates.len());
    let mut unlocked = Vec::with_capacity(candidates.len());
    for candidate in &candidates {
        let definition = match content.definition(candidate) {
            Ok(definition) => definition,
            Err(reason) => {
                unavailable.insert(reason);
                weights.push(None);
                unlocked.push(None);
                continue;
            }
        };
        let name = String::from_utf8_lossy(&candidate.token);
        let mut refused = |reason: String| {
            unavailable.insert(format!("tactic {name}: {reason}"));
        };
        weights.push(if side_known {
            context
                .weight(candidate, definition)
                .map_err(&mut refused)
                .ok()
        } else {
            None
        });
        unlocked.push(
            context
                .unlocked(candidate, definition, vision.ours())
                .map_err(&mut refused)
                .ok(),
        );
    }
    let chances = normalized_chances(&weights);
    let (icons, loc): (&dyn TextIcons, _) =
        (static_content.assets.as_ref(), &static_content.localisation);
    let mut menu = Menu::default();
    for name in ["filter_all", "filter_attack", "filter_defend"] {
        hide(&mut menu.values, name);
    }
    if let Some(popup) = static_content
        .assets
        .native_windows
        .gui_type(b"tactics_list_view")
    {
        preferred_description(&mut menu.values, popup, icons, loc, &mut unavailable);
    }
    match builtin(icons, loc, "TACTICS_LIST_VIEW_TITLE", &[]) {
        Ok(title) => text(&mut menu.values, "window_title", title),
        Err(reason) => withhold(
            &mut menu.values,
            "window_title",
            &mut unavailable,
            format!("the title: {reason}"),
        ),
    }
    let phase: Evaluation<&[u8]> = if detail.phase < 0 {
        Ok(b"PHASE_DEFAULT")
    } else {
        content
            .phases
            .get(detail.phase as usize)
            .map(Vec::as_slice)
            .ok_or_else(|| {
                format!(
                    "the combat's phase ID {} is beyond the content's {} phases",
                    detail.phase,
                    content.phases.len()
                )
            })
    };
    match phase.and_then(|phase| localize_named(icons, loc, "TACTICS_CURRENT_PHASE", "NAME", phase))
    {
        Ok(label) => text(&mut menu.values, "current_phase", label),
        Err(reason) => withhold(
            &mut menu.values,
            "current_phase",
            &mut unavailable,
            format!("the current phase: {reason}"),
        ),
    }
    let description = match builtin(icons, loc, "TACTICS_CURRENT_PHASE_DESC", &[]) {
        Ok(description) => Some(description),
        Err(reason) => {
            unavailable.insert(format!("the current phase's hover: {reason}"));
            None
        }
    };
    super::tooltips::set_hover(
        &mut menu.values,
        "current_phase",
        description.map(Into::into),
        None,
    );
    let mut order: Vec<usize> = (0..candidates.len()).collect();
    if unlocked.iter().all(Option::is_some) && chances.iter().all(Option::is_some) {
        native_sort(&mut order, |a, b| {
            unlocked[*a] > unlocked[*b]
                || (unlocked[*a] == unlocked[*b] && chances[*a] > chances[*b])
        });
    } else {
        unavailable.insert("selection chances or unlocks are incomplete; candidate order remains matching content order".into());
    }
    let scripted = scripted_text(frame, loc, &static_content.scripted, vision.ours(), nato);
    for index in order {
        let candidate = &candidates[index];
        let token = String::from_utf8_lossy(&candidate.token);
        let Ok(definition) = content.definition(candidate) else {
            continue;
        };
        match listed_for(definition, &context, vision.ours()) {
            Ok(true) => {}
            Ok(false) => continue,
            Err(reason) => {
                unavailable.insert(format!("tactic {token}'s {reason}"));
                continue;
            }
        }
        let mut row = entry_values(
            icons,
            &|name: &str| static_content.assets.has_sprite(name),
            loc,
            &content.phases,
            &token,
            candidate,
            definition,
            chances[index],
            unlocked[index],
            &mut unavailable,
        );
        let main = match unlocked[index] {
            Some(true) => {
                entry_tooltips::main(icons, loc, content, candidate, definition, &mut unavailable)
            }
            Some(false) => (|| {
                let text = scripted.as_ref().map_err(Clone::clone)?;
                let scripted_content = static_content
                    .scripted
                    .as_ref()
                    .as_ref()
                    .map_err(Clone::clone)?;
                let effects = scripted_content.effects()?;
                let effect_context = dashboard_effects::effect_description::Context::new(
                    text,
                    loc,
                    vision.ours(),
                    "common/combat_tactics.txt",
                    effects.view(None),
                );
                let mut refused = BTreeMap::new();
                let sources = dashboard_effects::effect_description::doctrine_tactic_sources(
                    &effect_context,
                    vision.ours(),
                    candidate.tactic_id,
                    |name| content.named_id(name),
                    &mut refused,
                );
                for (why, count) in refused {
                    unavailable.insert(format!(
                        "tactic {token}'s doctrine source hover ({count}): {why}"
                    ));
                }
                entry_tooltips::locked(icons, loc, &sources?)
            })(),
            None => Err("the viewing country's tactic unlock is unavailable".into()),
        };
        let requirements_body = if side_known {
            (|| {
                let text = scripted.as_ref().map_err(Clone::clone)?;
                let evaluator = Evaluator::new(&context.world, Some(&context));
                let mut refused = BTreeMap::new();
                let body = dashboard_text::triggers::description::describe(
                    &definition.blocks("trigger"),
                    &evaluator,
                    text,
                    loc,
                    Scopes::combat(),
                    &content.phases,
                    &|stored| {
                        Ok(if content.named_id(stored)? == 0 {
                            NULL_TACTIC_NAME.to_vec()
                        } else {
                            stored.to_vec()
                        })
                    },
                    &mut refused,
                );
                for (why, count) in refused {
                    unavailable.insert(format!(
                        "tactic {token}'s requirement description hover ({count}): {why}"
                    ));
                }
                body
            })()
        } else {
            Err("the viewing country's combat side is unavailable".into())
        };
        let requirements = entry_tooltips::requirements(
            icons,
            loc,
            &candidate.token,
            requirements_body,
            &mut unavailable,
        );
        let status = if side_known {
            entry_tooltips::status(
                icons,
                loc,
                &context,
                candidate,
                definition,
                &weights,
                index,
                &mut unavailable,
            )
        } else {
            Err("the viewing country's combat side is unavailable".into())
        };
        entry_tooltips::bind(
            &mut row,
            &token,
            main,
            requirements,
            status,
            &mut unavailable,
        );
        menu.entries.push(row);
    }
    for reason in by_reason(unavailable) {
        out.warnings.push(format!(
            "Possible tactics: {reason}; missing values remain unavailable."
        ));
    }
    out.tactics = menu;
    Ok(())
}

fn scripted_text<'a>(
    frame: &'a DecodedFrame,
    loc: &'a Localisation,
    content: &'a Result<dashboard_text::scripted_text::ScriptedContent, String>,
    ours: u32,
    nato: bool,
) -> Result<dashboard_text::scripted_text::ScriptedText<'a>, String> {
    content
        .as_ref()
        .map(|content| {
            dashboard_text::scripted_text::ScriptedText::new(frame, loc, content, ours)
                .viewing(ours)
                .with_nato_counters(nato)
        })
        .map_err(Clone::clone)
}

fn listed_for(definition: &Definition, context: &Context, ours: u32) -> Evaluation<bool> {
    let Some(only_show_for) = field(&definition.items, "only_show_for") else {
        return Ok(true);
    };
    let tag = c_string(only_show_for.value.scalar().unwrap_or_default());
    match (context.country_tags.get(tag), &context.countries) {
        (Some(slot), _) => Ok(*slot == ours),
        (None, Ok(())) => Ok(true),
        (None, Err(why)) => Err(format!(
            "only_show_for = {} names no recorded country, and {why}",
            shown(&only_show_for.value)
        )),
    }
}

#[expect(clippy::too_many_arguments, reason = "the text resources and each recorded fact of one tactic entry")]
fn entry_values(
    icons: &dyn TextIcons,
    has_sprite: &dyn Fn(&str) -> bool,
    loc: &Localisation,
    phases: &[Vec<u8>],
    token: &str,
    candidate: &Candidate,
    definition: &Definition,
    chance: Option<i64>,
    unlocked: Option<bool>,
    unavailable: &mut BTreeSet<String>,
) -> Values {
    let mut row = Values::new();
    hide(&mut row, "button_background");
    hide(&mut row, "command_power_cost");
    if let Some(unlocked) = unlocked {
        row.entry("Background".into()).or_default().frame = Some(if !unlocked {
            2
        } else {
            u32::from(definition.attacker)
        });
        row.entry("locked_icon".into()).or_default().hidden = unlocked;
    } else {
        hide(&mut row, "Background");
        hide(&mut row, "locked_icon");
    }
    match localize_named(icons, loc, "HEADER", "KEY", &candidate.token) {
        Ok(name) => text(&mut row, "tactics_name", name),
        Err(reason) => withhold(
            &mut row,
            "tactics_name",
            unavailable,
            format!("tactic {token}'s name: {reason}"),
        ),
    }
    match &definition.picture {
        Ok(picture) if has_sprite(picture) => sprite(&mut row, "tactics_icon", picture.clone()),
        Ok(picture) => withhold(
            &mut row,
            "tactics_icon",
            unavailable,
            format!("tactic {token}'s picture: the content lacks sprite {picture}"),
        ),
        Err(reason) => withhold(
            &mut row,
            "tactics_icon",
            unavailable,
            format!("tactic {token}'s picture: {reason}"),
        ),
    }
    if chance.is_none() {
        hide(&mut row, "tactics_chance");
    }
    if let Some(chance) = chance {
        let scaled = chance.wrapping_mul(100);
        let rounded = if scaled < 0 {
            scaled.wrapping_sub(50_000) / 100_000
        } else {
            scaled.wrapping_add(50_000) / 100_000
        };
        match builtin(
            icons,
            loc,
            "TACTIC_SELECTION_CHANCE",
            &[("CHANCE", Argument::Int32(rounded as i32))],
        ) {
            Ok(label) => text(&mut row, "tactics_chance", label),
            Err(reason) => withhold(
                &mut row,
                "tactics_chance",
                unavailable,
                format!("tactic {token}'s chance: {reason}"),
            ),
        }
    }
    let shown = [
        (definition.display_phase, "PHASE_DISPLAY"),
        (definition.phase, "PHASE_START"),
    ]
    .into_iter()
    .find(|(id, _)| *id >= 0);
    match shown {
        None => hide(&mut row, "phase"),
        Some((id, key)) => {
            let label = usize::try_from(id)
                .ok()
                .and_then(|index| phases.get(index))
                .ok_or_else(|| {
                    format!(
                        "phase ID {id} is beyond the content's {} phases",
                        phases.len()
                    )
                })
                .and_then(|phase| localize_named(icons, loc, key, "NAME", phase));
            match label {
                Ok(label) => text(&mut row, "phase", label),
                Err(reason) => withhold(
                    &mut row,
                    "phase",
                    unavailable,
                    format!("tactic {token}'s phase: {reason}"),
                ),
            }
        }
    }
    for (key, source, favorable) in [
        (
            "attacker_damage_value",
            "attacker",
            Some(definition.attacker),
        ),
        (
            "defender_damage_value",
            "defender",
            Some(!definition.attacker),
        ),
        ("combat_width_change_value", "combat_width", None),
        (
            "attacker_speed_value",
            "attacker_movement_speed",
            Some(definition.attacker),
        ),
        (
            "attacker_org_modifier_value",
            "attacker_org_damage_modifier",
            Some(definition.attacker),
        ),
        (
            "defender_org_modifier_value",
            "defender_org_damage_modifier",
            Some(definition.attacker),
        ),
    ] {
        let format = match favorable {
            None => "TACTIC_LIST_VALUE_NEUTRAL",
            Some(true) => "TACTIC_LIST_VALUE_GOOD",
            Some(false) => "TACTIC_LIST_VALUE_BAD",
        };
        let slot =
            effect_slot(source.as_bytes()).expect("every popup value is one of the six effects");
        let raw = definition.effects[slot];
        match builtin(icons, loc, format, &[("VAL", Argument::Fixed5(raw))]) {
            Ok(label) => text(&mut row, key, label),
            Err(reason) => withhold(
                &mut row,
                key,
                unavailable,
                format!("tactic {token}'s {source}: {reason}"),
            ),
        }
    }
    row
}

fn preferred_description(
    values: &mut Values,
    popup: &content_reader_gui::gui::native::Element,
    icons: &dyn TextIcons,
    loc: &Localisation,
    unavailable: &mut BTreeSet<String>,
) {
    let name = "preferred_tactic_desc_text";
    let Some(element) = popup.path_named(name) else {
        return;
    };
    let Some(authored) = element.text_box() else {
        return;
    };
    let label = if authored.context_aware && !authored.bound_text.nodes.is_empty() {
        Err("uses scoped bound_text, whose battle-popup localizer is unavailable".to_owned())
    } else {
        token(icons, loc, &authored.text)
    };
    match label {
        Ok(label) => {
            text(values, name, label);
            values.get_mut(name).expect("bound above").hidden = element.hide;
        }
        Err(reason) => withhold(
            values,
            name,
            unavailable,
            format!("the preferred tactic explanation: {reason}"),
        ),
    }
}

fn withhold(values: &mut Values, key: &str, unavailable: &mut BTreeSet<String>, reason: String) {
    let widget = values.entry(key.into()).or_default();
    widget.text = None;
    widget.sprite = None;
    widget.hidden = true;
    unavailable.insert(reason);
}

fn native_sort<T: Clone, F: Fn(&T, &T) -> bool>(values: &mut [T], less: F) {
    let len = values.len();
    sort_range(values, 0, len, len, &less);
}

fn sort_range<T: Clone, F: Fn(&T, &T) -> bool>(
    values: &mut [T],
    mut first: usize,
    mut last: usize,
    mut ideal: usize,
    less: &F,
) {
    loop {
        if last - first <= 32 {
            insertion_sort(&mut values[first..last], less);
            return;
        }
        if ideal == 0 {
            heap_sort(&mut values[first..last], less);
            return;
        }
        let (pivot_first, pivot_last) = partition(values, first, last, less);
        ideal = (ideal >> 1) + (ideal >> 2);
        if pivot_first - first < last - pivot_last {
            sort_range(values, first, pivot_first, ideal, less);
            first = pivot_last;
        } else {
            sort_range(values, pivot_last, last, ideal, less);
            last = pivot_first;
        }
    }
}

fn insertion_sort<T: Clone, F: Fn(&T, &T) -> bool>(values: &mut [T], less: &F) {
    for next in 1..values.len() {
        let value = values[next].clone();
        let mut hole = next;
        if less(&value, &values[0]) {
            while hole > 0 {
                values[hole] = values[hole - 1].clone();
                hole -= 1;
            }
        } else {
            while less(&value, &values[hole - 1]) {
                values[hole] = values[hole - 1].clone();
                hole -= 1;
            }
        }
        values[hole] = value;
    }
}

fn median_three<T, F: Fn(&T, &T) -> bool>(
    values: &mut [T],
    first: usize,
    middle: usize,
    last: usize,
    less: &F,
) {
    if less(&values[middle], &values[first]) {
        values.swap(middle, first);
    }
    if less(&values[last], &values[middle]) {
        values.swap(last, middle);
        if less(&values[middle], &values[first]) {
            values.swap(middle, first);
        }
    }
}

fn partition<T, F: Fn(&T, &T) -> bool>(
    values: &mut [T],
    first: usize,
    last: usize,
    less: &F,
) -> (usize, usize) {
    let middle = first + (last - first) / 2;
    let back = last - 1;
    if back - first > 40 {
        let step = (back - first + 1) / 8;
        median_three(values, first, first + step, first + 2 * step, less);
        median_three(values, middle - step, middle, middle + step, less);
        median_three(values, back - 2 * step, back - step, back, less);
        median_three(values, first + step, middle, back - step, less);
    } else {
        median_three(values, first, middle, back, less);
    }

    let mut pivot_first = middle;
    let mut pivot_last = middle + 1;
    while first < pivot_first
        && !less(&values[pivot_first - 1], &values[pivot_first])
        && !less(&values[pivot_first], &values[pivot_first - 1])
    {
        pivot_first -= 1;
    }
    while pivot_last < last
        && !less(&values[pivot_last], &values[pivot_first])
        && !less(&values[pivot_first], &values[pivot_last])
    {
        pivot_last += 1;
    }

    let mut scan_first = pivot_last;
    let mut scan_last = pivot_first;
    loop {
        while scan_first < last {
            if less(&values[pivot_first], &values[scan_first]) {
            } else if less(&values[scan_first], &values[pivot_first]) {
                break;
            } else {
                if pivot_last != scan_first {
                    values.swap(pivot_last, scan_first);
                }
                pivot_last += 1;
            }
            scan_first += 1;
        }
        while first < scan_last {
            let previous = scan_last - 1;
            if less(&values[previous], &values[pivot_first]) {
            } else if less(&values[pivot_first], &values[previous]) {
                break;
            } else {
                pivot_first -= 1;
                if pivot_first != previous {
                    values.swap(pivot_first, previous);
                }
            }
            scan_last -= 1;
        }
        if scan_last == first && scan_first == last {
            return (pivot_first, pivot_last);
        }
        if scan_last == first {
            if pivot_last != scan_first {
                values.swap(pivot_first, pivot_last);
            }
            pivot_last += 1;
            values.swap(pivot_first, scan_first);
            pivot_first += 1;
            scan_first += 1;
        } else if scan_first == last {
            scan_last -= 1;
            pivot_first -= 1;
            if scan_last != pivot_first {
                values.swap(scan_last, pivot_first);
            }
            pivot_last -= 1;
            values.swap(pivot_first, pivot_last);
        } else {
            scan_last -= 1;
            values.swap(scan_first, scan_last);
            scan_first += 1;
        }
    }
}

fn heap_sort<T: Clone, F: Fn(&T, &T) -> bool>(values: &mut [T], less: &F) {
    let len = values.len();
    for root in (0..len / 2).rev() {
        let value = values[root].clone();
        repair_heap(values, root, len, value, less);
    }
    for end in (1..len).rev() {
        let value = values[end].clone();
        values[end] = values[0].clone();
        repair_heap(values, 0, end, value, less);
    }
}

fn repair_heap<T: Clone, F: Fn(&T, &T) -> bool>(
    values: &mut [T],
    top: usize,
    len: usize,
    value: T,
    less: &F,
) {
    let last_parent = (len - 1) / 2;
    let mut hole = top;
    while hole < last_parent {
        let mut child = 2 * hole + 2;
        if less(&values[child], &values[child - 1]) {
            child -= 1;
        }
        values[hole] = values[child].clone();
        hole = child;
    }
    if hole == last_parent && len.is_multiple_of(2) {
        values[hole] = values[len - 1].clone();
        hole = len - 1;
    }
    while top < hole {
        let parent = (hole - 1) / 2;
        if !less(&values[parent], &value) {
            break;
        }
        values[hole] = values[parent].clone();
        hole = parent;
    }
    values[hole] = value;
}


fn by_reason(unavailable: BTreeSet<String>) -> BTreeSet<String> {
    let mut tactics: BTreeMap<String, usize> = BTreeMap::new();
    let mut reasons = BTreeSet::new();
    for reason in unavailable {
        let grouped = reason.strip_prefix("tactic ").and_then(|rest| {
            ["'s ", ": "]
                .into_iter()
                .filter_map(|mark| rest.find(mark).map(|at| (at, mark)))
                .filter(|(at, _)| *at > 0 && !rest[..*at].contains(char::is_whitespace))
                .min_by_key(|(at, _)| *at)
                .map(|(at, mark)| &rest[at + mark.len()..])
        });
        match grouped {
            Some(why) => *tactics.entry(why.to_owned()).or_default() += 1,
            None => {
                reasons.insert(reason);
            }
        }
    }
    reasons.extend(tactics.into_iter().map(|(why, count)| format!("{why} (in {count} tactic(s))")));
    reasons
}
