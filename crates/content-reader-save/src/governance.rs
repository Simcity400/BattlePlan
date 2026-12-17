
use std::{collections::BTreeMap, io};

use super::{
    Decimal, Item, SavedDate, Value, block, boolean, bytes, decimal, field, integer, invalid,
    required_bytes, scalar,
};

mod doctrine;
pub use doctrine::*;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pack {
    pub countries: BTreeMap<Vec<u8>, Country>,
    pub tech_sharing: Vec<TechSharing>,
    pub power_balances: Option<Vec<PowerBalance>>,
    pub doctrine: Option<Vec<DoctrineStatus>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DoctrineStatus {
    pub country: Option<Vec<u8>>,
    pub enable_tactic: Vec<i32>,
    pub folders: Vec<DoctrineFolder>,
    pub cost_reductions: Vec<Option<DoctrineCostReduction>>,
    pub daily_mastery: Vec<Option<DoctrineMasteryGrant>>,
    pub equipment_bonuses: Vec<DoctrineEquipmentBonus>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Country {
    pub capital: Option<i32>,
    pub original_capital: Option<i32>,
    pub politics: Option<Politics>,
    pub focus_tree: Option<Vec<u8>>,
    pub focus: Option<Focus>,
    pub research: Option<Research>,
    pub decisions: Option<Decisions>,
    pub dynamic_modifiers: Vec<DynamicModifier>,
    pub preferred_tactic: Option<i32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Politics {
    pub parties: BTreeMap<Vec<u8>, Decimal>,
    pub leaders: BTreeMap<Vec<u8>, Vec<PartyLeader>>,
    pub names: BTreeMap<Vec<u8>, PartyName>,
    pub ideas: Vec<Vec<u8>>,
    pub timed_ideas: Vec<TimedIdea>,
    pub ruling_party: Option<Vec<u8>>,
    pub last_election: Option<SavedDate>,
    pub election_frequency: Option<i32>,
    pub elections_allowed: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimedIdea {
    pub token: Vec<u8>,
    pub days: i32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PartyName {
    pub default: Option<bool>,
    pub keys: Option<(Vec<u8>, Vec<u8>)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartyLeader {
    pub ideology: Vec<u8>,
    pub character: (u32, u32),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Focus {
    pub current: Option<Vec<u8>>,
    pub continuous: Option<Vec<u8>>,
    pub progress: Option<Decimal>,
    pub paused: Option<bool>,
    pub completed: Vec<CompletedFocus>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompletedFocus {
    pub token: Vec<u8>,
    pub originator: Option<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Research {
    pub technologies: Vec<(Vec<u8>, Technology)>,
    pub slots: Vec<ResearchSlot>,
    pub next_bonus_id: Option<i32>,
    pub grants: Vec<ResearchGrant>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResearchGrant {
    pub cost: bool,
    pub id: i32,
    pub name: Vec<u8>,
    pub uses: i32,
    pub claims: i32,
    pub speed_raw: i64,
    pub ahead_raw: i64,
    pub cost_raw: i64,
    pub technologies: Vec<Vec<u8>>,
    pub categories: Vec<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Technology {
    pub level: Option<i32>,
    pub progress: Option<Decimal>,
    pub ahead_reduction: Option<Decimal>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResearchSlot {
    pub technology: Vec<u8>,
    pub points: Option<Decimal>,
    pub used_saved_points: Option<Decimal>,
    pub points_factor: Option<Decimal>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decisions {
    pub taken: Vec<Vec<u8>>,
    pub containers: [Vec<Decision>; 5],
    pub random_items: Vec<DecisionRandomItem>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecisionRandomItem {
    pub token: Vec<u8>,
    pub count: i32,
    pub target: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decision {
    pub token: Vec<u8>,
    pub days: i32,
    pub lifecycle: Option<i32>,
    pub target: Option<Target>,
    pub ignore: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Country(Vec<u8>),
    Numeric(u32),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DynamicModifier {
    pub token: Vec<u8>,
    pub scope_country: Option<Vec<u8>>,
    pub scope_state: Option<i32>,
    pub days: Option<i32>,
    pub enabled: bool,
    pub values: Vec<Decimal>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TechSharing {
    pub token: Vec<u8>,
    pub countries: Vec<Vec<u8>>,
    pub bonuses: Vec<Decimal>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PowerBalance {
    pub template: Vec<u8>,
    pub value: Decimal,
    pub left: Vec<u8>,
    pub right: Vec<u8>,
    pub trending: Vec<u8>,
    pub countries: Vec<Vec<u8>>,
    pub overrides: Vec<PowerBalanceOverride>,
    pub modifiers: Vec<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PowerBalanceOverride {
    pub side: Vec<u8>,
    pub gfx: Vec<u8>,
}

fn optional_integer<T: std::str::FromStr>(items: &[Item], key: &[u8]) -> io::Result<Option<T>> {
    field(items, key)?.map(|v| integer(scalar(v)?)).transpose()
}

fn required_literal(items: &[Item], key: &[u8]) -> io::Result<Vec<u8>> {
    bytes(items, key)?.ok_or_else(|| {
        invalid(format!(
            "missing governance {}",
            String::from_utf8_lossy(key)
        ))
    })
}

fn optional_block<'a>(items: &'a [Item], key: &[u8]) -> io::Result<Option<&'a [Item]>> {
    field(items, key)?.map(block).transpose()
}

fn required_bool(items: &[Item], key: &[u8]) -> io::Result<bool> {
    boolean(field(items, key)?.ok_or_else(|| invalid("missing governance boolean"))?)
}

fn list(items: &[Item], key: &[u8]) -> io::Result<Vec<Vec<u8>>> {
    optional_block(items, key)?
        .unwrap_or_default()
        .iter()
        .map(|item| {
            if item.key.is_some() {
                return Err(invalid("governance list contains a keyed element"));
            }
            scalar(&item.value).map(<[u8]>::to_vec)
        })
        .collect()
}

fn fixed_list(items: &[Item], key: &[u8]) -> io::Result<Vec<Decimal>> {
    list(items, key)?
        .iter()
        .map(|v| Decimal::parse(v))
        .collect()
}

fn parse_politics(items: &[Item]) -> io::Result<Politics> {
    let mut parties = BTreeMap::new();
    let mut leaders = BTreeMap::new();
    let mut names = BTreeMap::new();
    for party in optional_block(items, b"parties")?.unwrap_or_default() {
        let token = party
            .key
            .clone()
            .ok_or_else(|| invalid("party lacks token"))?;
        let fields = block(&party.value)?;
        let popularity = Decimal::parse(&required_bytes(fields, b"popularity")?)?;
        leaders.insert(token.clone(), party_leaders(fields)?);
        names.insert(token.clone(), party_name(fields)?);
        if parties.insert(token, popularity).is_some() {
            return Err(invalid("duplicate political party token"));
        }
    }
    Ok(Politics {
        parties,
        leaders,
        names,
        ideas: list(items, b"ideas")?,
        timed_ideas: items
            .iter()
            .filter(|item| item.keyword_is("timed_idea"))
            .map(|item| {
                let fields = block(&item.value)?;
                Ok(TimedIdea {
                    token: required_bytes(fields, b"idea")?,
                    days: integer(&required_bytes(fields, b"days")?)?,
                })
            })
            .collect::<io::Result<Vec<_>>>()?,
        ruling_party: bytes(items, b"ruling_party")?,
        last_election: bytes(items, b"last_election")?
            .map(|value| SavedDate::parse(&value))
            .transpose()?,
        election_frequency: optional_integer(items, b"election_frequency")?,
        elections_allowed: field(items, b"elections_allowed")?
            .map(boolean)
            .transpose()?,
    })
}

fn party_name(items: &[Item]) -> io::Result<PartyName> {
    let default = field(items, b"default")?.map(boolean).transpose()?;
    let name = bytes(items, b"name")?;
    let long_name = bytes(items, b"long_name")?;
    let keys = match (default, name, long_name) {
        (Some(false), Some(name), Some(long_name)) => Some((name, long_name)),
        (Some(false), _, _) => {
            return Err(invalid(
                "party writer emits name and long_name whenever default is false",
            ));
        }
        (_, None, None) => None,
        _ => {
            return Err(invalid(
                "party writer emits name and long_name only when default is false",
            ));
        }
    };
    Ok(PartyName { default, keys })
}

fn party_leaders(items: &[Item]) -> io::Result<Vec<PartyLeader>> {
    let Some(entries) = optional_block(items, b"country_leader")? else {
        return Ok(Vec::new());
    };
    if entries.is_empty() {
        return Err(invalid(
            "party writer emits country_leader only for a nonzero leader count",
        ));
    }
    entries
        .iter()
        .map(|entry| {
            if entry.key.is_some() {
                return Err(invalid("party country leader entry must be anonymous"));
            }
            let fields = block(&entry.value)?;
            let handle = super::null_permitted_handle(
                field(fields, b"character")?
                    .ok_or_else(|| invalid("party country leader lacks character"))?,
            )?;
            Ok(PartyLeader {
                ideology: required_bytes(fields, b"ideology")?,
                character: ((handle >> 32) as u32, handle as u32),
            })
        })
        .collect()
}

fn parse_focus(items: &[Item]) -> io::Result<Focus> {
    let mut completed = Vec::new();
    for entry in items
        .iter()
        .filter(|item| item.key.as_deref() == Some(b"completed"))
    {
        let (token, originator) = match &entry.value {
            Value::Scalar(token) => (token.clone(), None),
            Value::Block(pair) if pair.len() == 2 && pair.iter().all(|v| v.key.is_none()) => (
                scalar(&pair[1].value)?.to_vec(),
                Some(scalar(&pair[0].value)?.to_vec()),
            ),
            _ => {
                return Err(invalid(
                    "completed focus must be a token or originator/token pair",
                ));
            }
        };
        completed.push(CompletedFocus { token, originator });
    }
    Ok(Focus {
        current: bytes(items, b"current")?,
        continuous: bytes(items, b"current_continuous")?,
        progress: decimal(items, b"progress")?,
        paused: field(items, b"paused")?.map(boolean).transpose()?,
        completed,
    })
}

fn parse_research(items: &[Item]) -> io::Result<Research> {
    let mut technologies = Vec::new();
    for entry in optional_block(items, b"technologies")?.unwrap_or_default() {
        let token = entry
            .key
            .clone()
            .ok_or_else(|| invalid("technology lacks token"))?;
        let fields = block(&entry.value)?;
        let technology = Technology {
            level: optional_integer(fields, b"level")?,
            progress: decimal(fields, b"research_points")?,
            ahead_reduction: decimal(fields, b"ahead_reduction")?,
        };
        technologies.push((token, technology));
    }
    let mut slots = Vec::new();
    for entry in optional_block(items, b"slots")?.unwrap_or_default() {
        let technology = entry
            .key
            .clone()
            .ok_or_else(|| invalid("research slot lacks token"))?;
        let fields = block(&entry.value)?;
        slots.push(ResearchSlot {
            technology,
            points: decimal(fields, b"points")?,
            used_saved_points: decimal(fields, b"used_saved_points")?,
            points_factor: decimal(fields, b"points_factor")?,
        });
    }
    let mut grants = Vec::new();
    for cost in [false, true] {
        for item in items.iter().filter(|item| {
            item.key.as_deref()
                == Some(if cost {
                    b"limited_use_cost_reduction_bonus".as_slice()
                } else {
                    b"limited_use_bonus".as_slice()
                })
        }) {
            let fields = block(&item.value)?;
            let repeated = |key: &[u8]| {
                fields
                    .iter()
                    .filter(|field| field.key.as_deref() == Some(key))
                    .map(|field| scalar(&field.value).map(|value| value.to_vec()))
                    .collect::<io::Result<Vec<_>>>()
            };
            grants.push(ResearchGrant {
                cost,
                id: optional_integer(fields, b"id")?
                    .ok_or_else(|| invalid("research grant lacks ID"))?,
                name: required_literal(fields, b"name")?,
                uses: optional_integer(fields, b"uses")?.unwrap_or(0),
                claims: optional_integer(fields, b"claim")?.unwrap_or(0),
                speed_raw: decimal(fields, b"bonus")?.map_or(0, |value| value.raw),
                ahead_raw: decimal(fields, b"ahead_reduction")?.map_or(0, |value| value.raw),
                cost_raw: decimal(fields, b"cost_reduction")?.map_or(0, |value| value.raw),
                technologies: repeated(b"technology")?,
                categories: repeated(b"category")?,
            });
        }
    }
    Ok(Research {
        technologies,
        slots,
        next_bonus_id: optional_integer(items, b"next_bonus_id")?,
        grants,
    })
}

pub fn parse_decisions(items: &[Item]) -> io::Result<Decisions> {
    let mut containers: [Vec<Decision>; 5] = Default::default();
    for (kind, key) in [
        b"decision_to_re_enable".as_slice(),
        b"decision_to_remove",
        b"active_timed_decision",
        b"active_targeted_decision",
        b"active_targeted_timed_decision",
    ]
    .into_iter()
    .enumerate()
    {
        for entry in items.iter().filter(|item| item.key.as_deref() == Some(key)) {
            let fields = block(&entry.value)?;
            let targeted = kind >= 3;
            let lifecycle = if kind < 2 {
                None
            } else {
                let token = required_bytes(fields, b"state")?;
                let names = if targeted {
                    [
                        b"available".as_slice(),
                        b"completed",
                        b"re_enable_cooldown",
                        b"failed",
                        b"aborted",
                    ]
                } else {
                    [
                        b"active".as_slice(),
                        b"completed",
                        b"failed",
                        b"aborted",
                        b"re_enable_cooldown",
                    ]
                };
                Some(
                    names
                        .iter()
                        .position(|name| *name == token)
                        .ok_or_else(|| invalid("unserialized decision lifecycle token"))?
                        as i32,
                )
            };
            let target = if targeted {
                let token = required_bytes(fields, b"target")?;
                Some(
                    if token
                        .first()
                        .is_some_and(|b| b.is_ascii_digit() || *b == b'-' || *b == b'+')
                    {
                        Target::Numeric(integer::<i32>(&token)? as u32)
                    } else {
                        Target::Country(token)
                    },
                )
            } else {
                None
            };
            containers[kind].push(Decision {
                token: required_literal(fields, b"decision")?,
                days: integer(&required_bytes(fields, b"days")?)?,
                lifecycle,
                target,
                ignore: if targeted {
                    Some(required_bool(fields, b"ignore")?)
                } else {
                    None
                },
            });
        }
    }
    Ok(Decisions {
        taken: list(items, b"decisions_taken")?,
        containers,
        random_items: items
            .iter()
            .filter(|item| item.key.as_deref() == Some(b"random_item"))
            .map(|entry| {
                let fields = block(&entry.value)?;
                Ok(DecisionRandomItem {
                    token: required_literal(fields, b"decision")?,
                    count: integer(&required_bytes(fields, b"count")?)?,
                    target: integer(&required_bytes(fields, b"target")?)?,
                })
            })
            .collect::<io::Result<_>>()?,
    })
}

pub(crate) fn parse_dynamic_modifiers(items: &[Item]) -> io::Result<Vec<DynamicModifier>> {
    let Some(items) = optional_block(items, b"dynamic_modifier")? else {
        return Ok(Vec::new());
    };
    items
        .iter()
        .filter(|item| item.key.as_deref() == Some(b"modifier"))
        .map(|entry| {
            let fields = block(&entry.value)?;
            Ok(DynamicModifier {
                token: required_literal(fields, b"modifier")?,
                scope_country: bytes(fields, b"tag")?,
                scope_state: optional_integer(fields, b"state")?,
                days: optional_integer(fields, b"days")?,
                enabled: required_bool(fields, b"enabled")?,
                values: fixed_list(fields, b"value")?,
            })
        })
        .collect()
}

fn parse_power_balance(items: &[Item]) -> io::Result<PowerBalance> {
    let overrides = optional_block(items, b"sides")?
        .unwrap_or_default()
        .iter()
        .map(|entry| {
            if entry.key.is_some() {
                return Err(invalid("power-balance side must be anonymous"));
            }
            let fields = block(&entry.value)?;
            Ok(PowerBalanceOverride {
                side: bytes(fields, b"id")?
                    .ok_or_else(|| invalid("power-balance side lacks id"))?,
                gfx: bytes(fields, b"gfx")?
                    .ok_or_else(|| invalid("power-balance side lacks gfx"))?,
            })
        })
        .collect::<io::Result<Vec<_>>>()?;
    Ok(PowerBalance {
        template: required_literal(items, b"template")?,
        value: Decimal::parse(&required_bytes(items, b"value")?)?,
        left: bytes(items, b"left_side")?.ok_or_else(|| invalid("missing left side"))?,
        right: bytes(items, b"right_side")?.ok_or_else(|| invalid("missing right side"))?,
        trending: bytes(items, b"trending_side")?
            .ok_or_else(|| invalid("missing trending side"))?,
        countries: list(items, b"countries")?,
        overrides,
        modifiers: items
            .iter()
            .filter(|item| item.key.as_deref() == Some(b"modifier"))
            .map(|item| scalar(&item.value).map(<[u8]>::to_vec))
            .collect::<io::Result<_>>()?,
    })
}

pub fn parse(items: &[Item]) -> io::Result<Pack> {
    parse_with_countries(items, super::CountriesView::from_root(items)?)
}

pub(super) fn parse_with_countries(
    items: &[Item],
    countries: super::CountriesView<'_>,
) -> io::Result<Pack> {
    let country_items = countries.required()?;
    let mut countries = BTreeMap::new();
    for entry in country_items {
        let tag = entry
            .key
            .clone()
            .ok_or_else(|| invalid("governance country lacks tag"))?;
        let fields = block(&entry.value)?;
        let country = Country {
            capital: optional_integer(fields, b"capital")?,
            original_capital: optional_integer(fields, b"original_capital")?,
            politics: optional_block(fields, b"politics")?
                .map(parse_politics)
                .transpose()?,
            focus_tree: bytes(fields, b"focus_tree")?,
            focus: optional_block(fields, b"focus")?
                .map(parse_focus)
                .transpose()?,
            research: optional_block(fields, b"technology")?
                .map(parse_research)
                .transpose()?,
            decisions: optional_block(fields, b"decision_status")?
                .map(parse_decisions)
                .transpose()?,
            dynamic_modifiers: parse_dynamic_modifiers(fields)?,
            preferred_tactic: optional_integer(fields, b"preferred_tactic")?,
        };
        if countries.insert(tag, country).is_some() {
            return Err(invalid("duplicate governance country"));
        }
    }
    let tech_sharing = items
        .iter()
        .filter(|entry| entry.key.as_deref() == Some(b"tech_sharing_group"))
        .map(|entry| {
            let fields = block(&entry.value)?;
            let group = TechSharing {
                token: required_literal(fields, b"id")?,
                countries: list(fields, b"countries")?,
                bonuses: fixed_list(fields, b"bonuses")?,
            };
            if group.countries.len() != group.bonuses.len() {
                return Err(invalid("technology-sharing member/bonus lengths differ"));
            }
            Ok(group)
        })
        .collect::<io::Result<Vec<_>>>()?;
    let power_balances = optional_block(items, b"power_balance")?
        .map(|manager| {
            optional_block(manager, b"power_balances")?
                .unwrap_or_default()
                .iter()
                .map(|entry| {
                    if entry.key.is_some() {
                        return Err(invalid("power balance must be anonymous"));
                    }
                    parse_power_balance(block(&entry.value)?)
                })
                .collect::<io::Result<Vec<_>>>()
        })
        .transpose()?;
    let doctrine = optional_block(items, b"doctrine")?
        .map(parse_doctrine)
        .transpose()?;
    Ok(Pack {
        countries,
        tech_sharing,
        power_balances,
        doctrine,
    })
}

fn parse_doctrine(items: &[Item]) -> io::Result<Vec<DoctrineStatus>> {
    optional_block(items, b"countries")?
        .unwrap_or_default()
        .iter()
        .map(|entry| {
            if entry.key.is_some() {
                return Err(invalid("doctrine country status must be anonymous"));
            }
            let fields = block(&entry.value)?;
            let enable_tactic = optional_block(fields, b"enable_tactic")?
                .unwrap_or_default()
                .iter()
                .map(|item| {
                    if item.key.is_some() {
                        return Err(invalid("enable_tactic contains a keyed element"));
                    }
                    integer(scalar(&item.value)?)
                })
                .collect::<io::Result<Vec<i32>>>()?;
            Ok(DoctrineStatus {
                country: bytes(fields, b"country")?,
                enable_tactic,
                folders: doctrine::folders(fields)?,
                cost_reductions: doctrine::cost_reductions(fields)?,
                daily_mastery: doctrine::mastery_grants(fields)?,
                equipment_bonuses: doctrine::equipment_bonuses(fields)?,
            })
        })
        .collect()
}
