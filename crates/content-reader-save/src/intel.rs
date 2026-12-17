
use std::{collections::BTreeMap, io};

use super::{
    Decimal, GameDate, block, boolean, bytes, decimal, field, integer, invalid, required_block,
    required_bytes, scalar,
};
use content_reader_parser::parser::{Item, Value};
#[path = "intel_network_auxiliary.rs"]
pub mod network_auxiliary;
#[path = "intel_sources.rs"]
pub mod sources;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pack {
    pub countries: BTreeMap<Vec<u8>, Country>,
    pub global_variables: Option<Variables>,
    pub state_variables: Option<BTreeMap<u32, Option<Variables>>>,
    pub strategic_operatives: Option<BTreeMap<u32, StrategicOperative>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Country {
    pub sources: Option<sources::Sources>,
    pub radar_source: Option<sources::Reference>,
    pub token_source: Option<sources::Reference>,
    pub agency: Option<Agency>,
    pub diplomacy: Option<Diplomacy>,
    pub flags: Option<Vec<Flag>>,
    pub variables: Option<Variables>,
    pub operation_tokens: Option<OperationTokenManager>,
    pub incoming_actions: Option<Vec<IncomingAction>>,
    pub operations: Option<Operations>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IncomingAction {
    pub ordinal: u32,
    pub id: u64,
    pub kind: Vec<u8>,
    pub action_type: i32,
    pub initiator_matters: Option<bool>,
    pub actor: Vec<u8>,
    pub original_actor: Vec<u8>,
    pub recipient: Vec<u8>,
    pub original_recipient: Vec<u8>,
    pub date: GameDate,
    pub last_command_date: GameDate,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Agency {
    pub name: Option<Vec<u8>>,
    pub created: bool,
    pub upgrade_progress: Decimal,
    pub upgrade: Option<Vec<u8>>,
    pub upgrades: Vec<AgencyUpgradeLevel>,
    pub defense: Decimal,
    pub active_count: i32,
    pub unknown_f0: u32,
    pub admission_ceiling: i32,
    pub operatives: Vec<OperativeEntry>,
    pub captured: Vec<CapturedOperativeReference>,
    pub recruitment: Option<Recruitment>,
    pub cryptology: Option<Cryptology>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapturedOperativeReference {
    pub country: Option<Vec<u8>>,
    pub operative: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgencyUpgradeLevel {
    pub token: Vec<u8>,
    pub level: i32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Diplomacy {
    pub subjects: Option<Vec<Subject>>,
    pub autonomy: Option<Autonomy>,
    pub capitulated: Option<bool>,
    pub capitulated_date: Option<GameDate>,
    pub last_surrender_date: Option<GameDate>,
    pub faction_join_date: Option<GameDate>,
    pub legitimacy: Option<Decimal>,
    pub exile_host: Option<Vec<u8>>,
    pub exile_army_leaders: Option<i32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Autonomy {
    pub progress: Decimal,
    pub state: Vec<u8>,
    pub previous: Option<Vec<u8>>,
    pub next: Option<Vec<u8>>,
    pub last_modified: GameDate,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subject {
    pub roster_owner: Vec<u8>,
    pub target: Vec<u8>,
    pub first: Vec<u8>,
    pub second: Vec<u8>,
    pub state: Option<Vec<u8>>,
    pub autonomy_ratio: Decimal,
    pub start_date: Option<GameDate>,
    pub end_date: Option<GameDate>,
    pub cancel: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Flag {
    pub name: Vec<u8>,
    pub value: i16,
    pub date: GameDate,
    pub remaining_days: Option<i16>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Variables {
    pub entries: Vec<Variable>,
    pub seed: Option<u32>,
    pub reserved_entries: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Variable {
    pub name: Vec<u8>,
    pub value: Decimal,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OperationTokenManager {
    pub operation_assets: Option<Vec<OperationTokens>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OperationTokens {
    pub target: Vec<u8>,
    pub names: Vec<Vec<u8>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Operations {
    pub priority: Option<i32>,
    pub finished: Option<Vec<Item>>,
    pub running: Option<Vec<OperationInstance>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OperationInstance {
    pub definition: Vec<u8>,
    pub id: u64,
    pub target: Vec<u8>,
    pub target_province: Option<u32>,
    pub date: Option<GameDate>,
    pub duration: Option<i32>,
    pub phases: Option<Vec<Vec<u8>>>,
    pub operative_slots: Option<Vec<OperationSlot>>,
    pub civilian_factories: Option<Decimal>,
    pub total: Option<Decimal>,
    pub resources: Option<Vec<OperationResource>>,
    pub equipment: Option<super::air::EquipmentPool>,
    pub terminal: bool,
    pub bonus: bool,
    pub detected: bool,
    pub effect_description: Option<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OperationResource {
    Equipment { archetype: Vec<u8>, amount: Decimal },
    Factories { amount: i32, days: i32 },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OperationSlot {
    pub operative: Option<u64>,
    pub mission: Option<Vec<Item>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OperativeEntry {
    pub id: u64,
    pub name: Option<Vec<u8>>,
    pub skill: Option<i32>,
    pub experience: Option<Decimal>,
    pub nationalities: Vec<Vec<u8>>,
    pub captured: Option<Vec<u8>>,
    pub capture_date: Option<GameDate>,
    pub cooldown_reason: Option<Vec<u8>>,
    pub cooldown_start_date: Option<GameDate>,
    pub cooldown_end_date: Option<GameDate>,
    pub state: Option<Vec<u8>>,
    pub operation: Option<u64>,
    pub mission_present: bool,
    pub mission_name: Option<Vec<u8>>,
    pub mission_target: Option<Vec<u8>>,
    pub mission_state: Option<i32>,
    pub mission_ideology: Option<Vec<u8>>,
    pub gfx: Option<Vec<u8>>,
    pub codename: Option<super::units::DivisionName>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recruitment {
    pub recruitable: Vec<OperativeEntry>,
    pub not_to_spy_master: Vec<OperativeEntry>,
    pub other_rosters: Vec<(Vec<u8>, Vec<OperativeEntry>)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cryptology {
    pub targets: Option<Vec<CryptologyTarget>>,
    pub intel_source_country: Option<Vec<u8>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CryptologyTarget {
    pub target: Vec<u8>,
    pub amount: Option<Decimal>,
    pub date: Option<GameDate>,
    pub decryption: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IntelNetworkEntry {
    pub auxiliary: network_auxiliary::Network,
    pub target: Vec<u8>,
    pub source: Option<sources::Reference>,
    pub coverage: Option<NetworkCoverage>,
    pub strength_sum: Option<Decimal>,
    pub strength_sum_over_cores: Option<Decimal>,
    pub state_strength_max: Option<Decimal>,
    pub state_ids: Vec<i32>,
    pub strengths: Vec<Decimal>,
    pub gains: Vec<Decimal>,
    pub gains_from_operatives: Vec<Decimal>,
    pub gains_from_adjacency: Vec<Decimal>,
    pub local_quiet: Vec<bool>,
    pub subnetworks: Vec<SavedSubnetwork>,
    pub selectors: Vec<i32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NetworkCoverage {
    pub core_states: i32,
    pub controlled_states: i32,
    pub owned_worth: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedSubnetwork {
    pub strength: Decimal,
    pub gain_factor: Decimal,
    pub strength_target: Decimal,
    pub target_from_operatives: Decimal,
    pub target_from_counterintelligence: Decimal,
    pub quiet: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StrategicOperative {
    pub index: u32,
    pub networks: Vec<IntelNetworkEntry>,
    pub mission_activity: Option<Decimal>,
    pub operation_activity: Option<Decimal>,
    pub trade_influence: Option<Vec<(Vec<u8>, Decimal)>>,
    pub diplomatic_pressure: Option<Vec<SavedPressure>>,
    pub recent_propaganda_effort: Vec<PropagandaEffort>,
    pub propaganda_weekly_drift: PropagandaEffort,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PropagandaEffort {
    pub stability: i64,
    pub war_support: i64,
}

fn parse_propaganda_effort(value: &Value) -> io::Result<PropagandaEffort> {
    let fields = block(value)?;
    Ok(PropagandaEffort {
        stability: super::economy::FuelQuantity::parse(&required_bytes(fields, b"stability")?)?
            .raw()?,
        war_support: super::economy::FuelQuantity::parse(&required_bytes(fields, b"war_support")?)?
            .raw()?,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedPressure {
    pub country: Vec<u8>,
    pub opinion: i64,
    pub tension: i64,
}

fn date(items: &[Item], key: &[u8]) -> io::Result<Option<GameDate>> {
    bytes(items, key)?
        .map(|value| GameDate::parse(&value))
        .transpose()
}

fn parse_agency(items: &[Item]) -> io::Result<Agency> {
    let mut operatives = Vec::new();
    for item in items
        .iter()
        .filter(|item| item.key.as_deref() == Some(b"operative"))
    {
        operatives.push(parse_operative_entry(block(&item.value)?)?);
    }
    let active_count = i32::try_from(operatives.len())
        .map_err(|_| invalid("saved agency active count exceeds i32"))?;
    let recruitment = field(items, b"recruitment")?
        .map(|value| parse_recruitment(block(value)?))
        .transpose()?;
    let cryptology = field(items, b"cryptology")?
        .map(|value| parse_cryptology(block(value)?))
        .transpose()?;
    let captured = field(items, b"captured")?
        .map(|value| {
            let entries = block(value)?;
            if entries.is_empty() {
                return Err(invalid(
                    "agency writer omits an empty captured-operative roster",
                ));
            }
            entries
                .iter()
                .map(|entry| {
                    if entry.key.is_some() {
                        return Err(invalid("captured-operative entry must be anonymous"));
                    }
                    let fields = block(&entry.value)?;
                    Ok(CapturedOperativeReference {
                        country: bytes(fields, b"country")?,
                        operative: super::null_permitted_handle(
                            field(fields, b"operative")?
                                .ok_or_else(|| invalid("captured entry lacks operative"))?,
                        )?,
                    })
                })
                .collect::<io::Result<Vec<_>>>()
        })
        .transpose()?
        .unwrap_or_default();
    Ok(Agency {
        name: bytes(items, b"name")?,
        created: field(items, b"is_created")?
            .map(boolean)
            .transpose()?
            .unwrap_or(false),
        upgrade_progress: decimal(items, b"upgrade_progress")?.unwrap_or(Decimal::parse(b"0")?),
        upgrade: bytes(items, b"upgrade")?,
        upgrades: field(items, b"upgrades")?
            .map(parse_agency_upgrades)
            .transpose()?
            .unwrap_or_default(),
        defense: Decimal::parse(&required_bytes(items, b"defense")?)?,
        active_count,
        unknown_f0: integer::<i32>(&required_bytes(items, b"max_operative_count")?)? as u32,
        admission_ceiling: integer(&required_bytes(items, b"usable_operative_slots")?)?,
        operatives,
        captured,
        recruitment,
        cryptology,
    })
}

fn parse_agency_upgrades(value: &Value) -> io::Result<Vec<AgencyUpgradeLevel>> {
    let mut entries = Vec::new();
    for entry in block(value)? {
        let token = entry
            .key
            .as_ref()
            .filter(|name| !name.is_empty())
            .ok_or_else(|| invalid("agency upgrades entry lacks its definition token"))?;
        let refuse = || {
            invalid(format!(
                "agency upgrade {} is not a signed i32 scalar assignment",
                String::from_utf8_lossy(token)
            ))
        };
        if entry.operator != content_reader_parser::parser::Operator::Equals {
            return Err(refuse());
        }
        let level = integer(scalar(&entry.value).map_err(|_| refuse())?).map_err(|_| refuse())?;
        entries.push(AgencyUpgradeLevel {
            token: token.clone(),
            level,
        });
    }
    if entries.is_empty() {
        return Err(invalid("native agency writer omits empty upgrades lists"));
    }
    Ok(entries)
}

fn parse_operative_entry(items: &[Item]) -> io::Result<OperativeEntry> {
    let id = super::object_id(items)?;
    let nationalities = field(items, b"nationalities")?
        .map(|value| {
            let mut tags = Vec::new();
            for entry in block(value)? {
                if entry.key.is_some() {
                    return Err(invalid("operative nationalities must be an anonymous list"));
                }
                let tag = scalar(&entry.value)?.to_vec();
                if tag.is_empty() {
                    return Err(invalid("operative nationality tag is empty"));
                }
                tags.push(tag);
            }
            Ok::<_, io::Error>(tags)
        })
        .transpose()?
        .unwrap_or_default();
    let captured = bytes(items, b"captured")?.filter(|tag| !tag.is_empty());
    let capture_date = date(items, b"capture_date")?;
    if captured.is_none() != capture_date.is_none() {
        return Err(invalid(
            "operative capturer tag and capture date must be emitted together",
        ));
    }
    let (mission_present, mission_name, mission_target, mission_state, mission_ideology) =
        match field(items, b"mission")? {
            None => (false, None, None, None, None),
            Some(value) => {
                let fields = block(value)?;
                if fields.len() != 1 {
                    return Err(invalid(
                        "operative mission must contain exactly one definition",
                    ));
                }
                let name = fields[0]
                    .key
                    .clone()
                    .filter(|name| !name.is_empty())
                    .ok_or_else(|| invalid("operative mission lacks its definition name"))?;
                let definition = block(&fields[0].value)?;
                let target = bytes(definition, b"target")?;
                if target.as_ref().is_some_and(|target| target.is_empty()) {
                    return Err(invalid("operative mission target is empty"));
                }
                let state = field(definition, b"state")?
                    .map(|value| integer(scalar(value)?))
                    .transpose()?;
                let ideology = bytes(definition, b"ideology")?;
                if ideology
                    .as_ref()
                    .is_some_and(|ideology| ideology.is_empty())
                {
                    return Err(invalid("operative mission ideology is empty"));
                }
                (true, Some(name), target, state, ideology)
            }
        };
    Ok(OperativeEntry {
        id,
        name: bytes(items, b"name")?,
        skill: field(items, b"skill")?
            .map(|value| integer(scalar(value)?))
            .transpose()?,
        experience: decimal(items, b"experience")?,
        nationalities,
        captured,
        capture_date,
        cooldown_reason: bytes(items, b"cooldown_reason")?,
        cooldown_start_date: date(items, b"leader_cooldown_start_date")?,
        cooldown_end_date: date(items, b"leader_modifier_enable_date")?,
        state: bytes(items, b"state")?,
        operation: field(items, b"operation")?
            .map(super::typed_handle)
            .transpose()?,
        mission_present,
        mission_name,
        mission_target,
        mission_state,
        mission_ideology,
        gfx: match bytes(items, b"gfx")? {
            Some(gfx) if gfx.is_empty() => {
                return Err(invalid("the leader writer omits an empty portrait gfx"));
            }
            gfx => gfx,
        },
        codename: field(items, b"codename")?
            .map(|value| super::units::division_name(block(value)?))
            .transpose()?,
    })
}

fn parse_recruitment_list(value: &Value) -> io::Result<Vec<OperativeEntry>> {
    let mut entries = Vec::new();
    for entry in block(value)? {
        if entry.key.is_some() {
            return Err(invalid(
                "recruitment list must hold anonymous operative blocks",
            ));
        }
        entries.push(parse_operative_entry(block(&entry.value)?)?);
    }
    Ok(entries)
}

fn parse_recruitment(items: &[Item]) -> io::Result<Recruitment> {
    let mut other_rosters = Vec::new();
    for item in items {
        let key = item
            .key
            .as_deref()
            .ok_or_else(|| invalid("recruitment roster lacks its saved name"))?;
        if key != b"recruitable_operatives" && key != b"recruitable_operatives_not_to_spy_master" {
            other_rosters.push((key.to_vec(), parse_recruitment_list(&item.value)?));
        }
    }
    Ok(Recruitment {
        recruitable: field(items, b"recruitable_operatives")?
            .map(parse_recruitment_list)
            .transpose()?
            .unwrap_or_default(),
        not_to_spy_master: field(items, b"recruitable_operatives_not_to_spy_master")?
            .map(parse_recruitment_list)
            .transpose()?
            .unwrap_or_default(),
        other_rosters,
    })
}

fn parse_cryptology(items: &[Item]) -> io::Result<Cryptology> {
    let targets = field(items, b"targets")?
        .map(|value| {
            let mut result = Vec::new();
            let mut seen = std::collections::BTreeSet::new();
            for entry in block(value)? {
                if entry.key.is_some() {
                    return Err(invalid("cryptology targets must be anonymous blocks"));
                }
                let fields = block(&entry.value)?;
                let target = required_bytes(fields, b"target")?;
                if !seen.insert(target.clone()) {
                    return Err(invalid("duplicate cryptology target"));
                }
                let decryption = field(fields, b"decryption")?.map(boolean).transpose()?;
                if decryption == Some(false) {
                    return Err(invalid(
                        "cryptology decryption explicitly saves no; native writer omits an unset flag",
                    ));
                }
                result.push(CryptologyTarget {
                    target,
                    amount: decimal(fields, b"amount")?,
                    date: date(fields, b"date")?,
                    decryption,
                });
            }
            if result.is_empty() {
                return Err(invalid("native cryptology writer omits empty target lists"));
            }
            Ok::<_, io::Error>(result)
        })
        .transpose()?;
    let intel_source_country = field(items, b"intel_source")?
        .map(|value| {
            let fields = block(value)?;
            bytes(fields, b"country")
        })
        .transpose()?
        .flatten();
    Ok(Cryptology {
        targets,
        intel_source_country,
    })
}

fn parse_intel_network_entry(items: &[Item]) -> io::Result<IntelNetworkEntry> {
    let target = required_bytes(items, b"target")?;
    let inner = required_block(items, b"intel_network")?;
    let has_states = field(inner, b"state_id")?.is_some();
    let list = |key: &[u8]| -> io::Result<&[Item]> {
        match field(inner, key)? {
            Some(value) => block(value),
            None if !has_states => Ok(&[]),
            None => Err(invalid(format!(
                "intel network lacks {}",
                String::from_utf8_lossy(key)
            ))),
        }
    };
    if !has_states
        && [
            b"strength".as_slice(),
            b"sub_network_id",
            b"gain",
            b"gain_breakdown",
        ]
        .iter()
        .any(|key| inner.iter().any(|item| item.key.as_deref() == Some(*key)))
    {
        return Err(invalid("intel network parallel arrays lack state_id"));
    }
    let mut state_ids = Vec::new();
    for entry in list(b"state_id")? {
        if entry.key.is_some() {
            return Err(invalid("intel state_id list must be anonymous"));
        }
        state_ids.push(integer(scalar(&entry.value)?)?);
    }
    let mut strengths = Vec::new();
    for entry in list(b"strength")? {
        if entry.key.is_some() {
            return Err(invalid("intel strength list must be anonymous"));
        }
        strengths.push(Decimal::parse(scalar(&entry.value)?)?);
    }
    let mut selectors = Vec::new();
    for entry in list(b"sub_network_id")? {
        if entry.key.is_some() {
            return Err(invalid("intel sub_network_id list must be anonymous"));
        }
        selectors.push(integer(scalar(&entry.value)?)?);
    }
    let mut gains = Vec::new();
    for entry in list(b"gain")? {
        if entry.key.is_some() {
            return Err(invalid("intel gain list must be anonymous"));
        }
        gains.push(Decimal::parse(scalar(&entry.value)?)?);
    }
    let mut gains_from_operatives = Vec::new();
    let mut gains_from_adjacency = Vec::new();
    for entry in list(b"gain_breakdown")? {
        if entry.key.is_some() {
            return Err(invalid("intel gain_breakdown list must be anonymous"));
        }
        let parts = block(&entry.value)?;
        gains_from_operatives.push(Decimal::parse(&required_bytes(parts, b"operatives")?)?);
        gains_from_adjacency.push(Decimal::parse(&required_bytes(parts, b"adjacencies")?)?);
    }
    let local_quiet = field(inner, b"sub_network_is_quiet")?
        .map(|value| {
            block(value)?
                .iter()
                .map(|entry| {
                    if entry.key.is_some() {
                        return Err(invalid("intel sub_network_is_quiet list must be anonymous"));
                    }
                    boolean(&entry.value)
                })
                .collect::<io::Result<Vec<_>>>()
        })
        .transpose()?
        .unwrap_or_default();
    if state_ids.len() != strengths.len()
        || state_ids.len() != selectors.len()
        || state_ids.len() != gains.len()
        || state_ids.len() != gains_from_operatives.len()
    {
        return Err(invalid("intel parallel arrays have different lengths"));
    }
    if has_states && state_ids.is_empty() {
        return Err(invalid(
            "native intel network writer omits empty state lists",
        ));
    }
    let mut seen = std::collections::BTreeSet::new();
    for id in &state_ids {
        if !seen.insert(*id) {
            return Err(invalid("duplicate intel state id in network"));
        }
    }
    let mut subnetworks = Vec::new();
    if let Some(value) = field(items, b"sub_intel_networks")? {
        for entry in block(value)? {
            if entry.key.is_some() {
                return Err(invalid("intel subnetworks list must be anonymous"));
            }
            let fields = block(&entry.value)?;
            let required = |key: &[u8]| -> io::Result<Decimal> {
                decimal(fields, key)?.ok_or_else(|| {
                    invalid(format!(
                        "intel subnetwork lacks saved {}",
                        String::from_utf8_lossy(key)
                    ))
                })
            };
            let modifiers = required_block(fields, b"modifiers")?;
            subnetworks.push(SavedSubnetwork {
                strength: required(b"strength")?,
                gain_factor: decimal(modifiers, b"intel_network_gain_factor")?.ok_or_else(
                    || invalid("intel subnetwork lacks saved intel_network_gain_factor"),
                )?,
                strength_target: required(b"sub_network_strength_target")?,
                target_from_operatives: required(b"sub_network_strength_target_from_operatives")?,
                target_from_counterintelligence: required(
                    b"sub_network_strength_target_from_counterintelligence",
                )?,
                quiet: field(fields, b"sub_network_is_quiet")?
                    .map(boolean)
                    .transpose()?
                    .unwrap_or(false),
            });
        }
    }
    for selector in &selectors {
        if *selector >= 0 && *selector as usize >= subnetworks.len() {
            return Err(invalid(
                "intel subnetwork selector outside saved subnetworks",
            ));
        }
    }
    Ok(IntelNetworkEntry {
        auxiliary: network_auxiliary::parse(items, inner)?,
        target,
        source: field(items, b"intel_source")?
            .map(sources::reference)
            .transpose()?,
        coverage: field(items, b"coverage")?
            .map(|value| {
                let fields = block(value)?;
                Ok::<_, io::Error>(NetworkCoverage {
                    core_states: integer(&required_bytes(fields, b"core_states")?)?,
                    controlled_states: integer(&required_bytes(fields, b"controlled_states")?)?,
                    owned_worth: integer(&required_bytes(fields, b"owned_worth")?)?,
                })
            })
            .transpose()?,
        strength_sum: decimal(items, b"strength_sum")?,
        strength_sum_over_cores: decimal(items, b"strength_sum_over_cores")?,
        state_strength_max: decimal(items, b"state_strength_max")?,
        state_ids,
        strengths,
        gains,
        gains_from_operatives,
        gains_from_adjacency,
        local_quiet,
        subnetworks,
        selectors,
    })
}

fn parse_strategic_operatives(items: &[Item]) -> io::Result<BTreeMap<u32, StrategicOperative>> {
    let mut result = BTreeMap::new();
    for item in required_block(items, b"strategic_operative")? {
        let index = integer::<u32>(
            item.key
                .as_deref()
                .ok_or_else(|| invalid("strategic operative lacks its numeric index key"))?,
        )?;
        let mut networks = Vec::new();
        let mut seen_targets = std::collections::BTreeSet::new();
        let fields = block(&item.value)?;
        for entry in fields
            .iter()
            .filter(|entry| entry.key.as_deref() == Some(b"intel_network"))
        {
            let network = parse_intel_network_entry(block(&entry.value)?)?;
            if !seen_targets.insert(network.target.clone()) {
                return Err(invalid(
                    "duplicate intel network target for operative index",
                ));
            }
            networks.push(network);
        }
        let level = |key: &[u8]| {
            field(fields, key)?
                .map(|value| {
                    decimal(block(value)?, b"value")?.ok_or_else(|| {
                        invalid(format!(
                            "strategic operative {} lacks its value",
                            String::from_utf8_lossy(key)
                        ))
                    })
                })
                .transpose()
        };
        let operative = StrategicOperative {
            index,
            networks,
            mission_activity: level(b"subversive_activity_level".as_slice())?,
            operation_activity: level(b"danger_level".as_slice())?,
            trade_influence: field(fields, b"trade_influence_modifier_of_buyers")?
                .map(parse_trade_influence)
                .transpose()?,
            diplomatic_pressure: field(fields, b"diplomatic_pressure_from_countries")?
                .map(parse_diplomatic_pressure)
                .transpose()?,
            recent_propaganda_effort: field(fields, b"recent_propaganda_effort")?
                .map(|value| {
                    block(value)?
                        .iter()
                        .map(|entry| {
                            if entry.key.is_some() {
                                return Err(invalid("propaganda effort history entry is keyed"));
                            }
                            parse_propaganda_effort(&entry.value)
                        })
                        .collect::<io::Result<Vec<_>>>()
                })
                .transpose()?
                .unwrap_or_default(),
            propaganda_weekly_drift: field(fields, b"propaganda_weekly_drift")?
                .map(parse_propaganda_effort)
                .transpose()?
                .unwrap_or_default(),
        };
        if result.insert(index, operative).is_some() {
            return Err(invalid("duplicate strategic operative index"));
        }
    }
    Ok(result)
}

fn influence_entry<'a>(entry: &'a Item, map: &str) -> io::Result<(Vec<u8>, &'a Value)> {
    let refuse = || invalid(format!("{map} entry must hold a country and its value"));
    if entry.key.is_some() {
        return Err(refuse());
    }
    let parts = block(&entry.value)?;
    let [country, payload] = parts else {
        return Err(refuse());
    };
    if country.key.is_some() || payload.key.is_some() {
        return Err(refuse());
    }
    let country = scalar(&country.value)?.to_vec();
    if country.is_empty() {
        return Err(refuse());
    }
    Ok((country, &payload.value))
}

fn parse_trade_influence(value: &Value) -> io::Result<Vec<(Vec<u8>, Decimal)>> {
    const MAP: &str = "trade_influence_modifier_of_buyers";
    let mut entries = Vec::new();
    for entry in block(value)? {
        let (country, amount) = influence_entry(entry, MAP)?;
        entries.push((country, Decimal::parse(scalar(amount)?)?));
    }
    if entries.is_empty() {
        return Err(invalid(format!("native writer omits an empty {MAP}")));
    }
    Ok(entries)
}

fn parse_diplomatic_pressure(value: &Value) -> io::Result<Vec<SavedPressure>> {
    const MAP: &str = "diplomatic_pressure_from_countries";
    let mut entries = Vec::new();
    for entry in block(value)? {
        let (country, payload) = influence_entry(entry, MAP)?;
        let fields = block(payload)?;
        entries.push(SavedPressure {
            country,
            opinion: super::economy::FuelQuantity::parse(&required_bytes(fields, b"opinion")?)?
                .raw()?,
            tension: super::economy::FuelQuantity::parse(&required_bytes(fields, b"tension")?)?
                .raw()?,
        });
    }
    if entries.is_empty() {
        return Err(invalid(format!("native writer omits an empty {MAP}")));
    }
    Ok(entries)
}

fn parse_subject(owner: &[u8], target: &[u8], items: &[Item]) -> io::Result<Subject> {
    let cancel = field(items, b"cancel")?.map(boolean).transpose()?;
    if cancel == Some(false) {
        return Err(invalid(
            "subject relation explicitly saves an unset cancel flag",
        ));
    }
    let cancel = cancel.unwrap_or(false);
    let start_date = date(items, b"start_date")?;
    let end_date = date(items, b"end_date")?;
    if cancel == start_date.is_some() {
        return Err(invalid(
            "subject relation must save start_date exactly when not cancelled",
        ));
    }
    if let (Some(start), Some(end)) = (start_date, end_date)
        && start.engine_hour()? >= end.engine_hour()?
    {
        return Err(invalid("subject relation end_date is not after start_date"));
    }
    Ok(Subject {
        roster_owner: owner.to_vec(),
        target: target.to_vec(),
        first: required_bytes(items, b"first")?,
        second: required_bytes(items, b"second")?,
        state: bytes(items, b"autonomy_state")?,
        autonomy_ratio: decimal(items, b"value")?.unwrap_or(Decimal::parse(b"0")?),
        start_date,
        end_date,
        cancel,
    })
}

fn parse_diplomacy(owner: &[u8], items: &[Item]) -> io::Result<Diplomacy> {
    let capitulated = field(items, b"capitulated")?.map(boolean).transpose()?;
    let capitulated_date = date(items, b"capitulated_date")?;
    if capitulated == Some(false) || capitulated.is_some() != capitulated_date.is_some() {
        return Err(invalid(
            "capitulation flag and date must be emitted together for a true flag",
        ));
    }
    let subjects = field(items, b"active_relations")?
        .map(|value| {
            let mut result = Vec::new();
            for relation in block(value)? {
                let target = relation
                    .key
                    .as_deref()
                    .filter(|tag| !tag.is_empty())
                    .ok_or_else(|| invalid("active relation lacks its country target"))?;
                if let Some(subject) = field(block(&relation.value)?, b"puppet")? {
                    result.push(parse_subject(owner, target, block(subject)?)?);
                }
            }
            Ok::<_, io::Error>(result)
        })
        .transpose()?;
    Ok(Diplomacy {
        subjects,
        autonomy: field(items, b"autonomy_state")?
            .map(|value| {
                let fields = block(value)?;
                Ok::<_, io::Error>(Autonomy {
                    progress: decimal(fields, b"progress")?
                        .ok_or_else(|| invalid("autonomy lacks saved progress"))?,
                    state: required_bytes(fields, b"current_state")?,
                    previous: bytes(fields, b"prev_state")?,
                    next: bytes(fields, b"next_state")?,
                    last_modified: GameDate::parse(&required_bytes(
                        fields,
                        b"last_modified_autonomy_date",
                    )?)?,
                })
            })
            .transpose()?,
        capitulated,
        capitulated_date,
        last_surrender_date: date(items, b"last_surrender_date")?,
        faction_join_date: date(items, b"faction_join_date")?,
        legitimacy: decimal(items, b"legitimacy")?,
        exile_host: bytes(items, b"hosting_our_government_in_exile")?,
        exile_army_leaders: bytes(items, b"exile_army_leaders")?
            .map(|value| integer(&value))
            .transpose()?,
    })
}

pub(super) fn parse_flags(items: &[Item]) -> io::Result<Vec<Flag>> {
    let mut result = Vec::new();
    for item in items {
        let name = item
            .key
            .clone()
            .ok_or_else(|| invalid("saved flag lacks its literal key"))?;
        let items = block(&item.value)?;
        let remaining_days = bytes(items, b"days")?
            .map(|value| integer::<i16>(&value))
            .transpose()?;
        if remaining_days.is_some_and(|days| days <= 0) {
            return Err(invalid("saved flag duration must be positive when present"));
        }
        result.push(Flag {
            name,
            value: integer(&required_bytes(items, b"value")?)?,
            date: GameDate::parse(&required_bytes(items, b"date")?)?,
            remaining_days,
        });
    }
    Ok(result)
}

fn parse_operation_tokens(items: &[Item]) -> io::Result<Vec<OperationTokens>> {
    let mut result = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for item in items {
        let target = item
            .key
            .clone()
            .ok_or_else(|| invalid("operation token list lacks target country"))?;
        if !seen.insert(target.clone()) {
            return Err(invalid("duplicate operation-token target country"));
        }
        let mut names = Vec::new();
        for name in block(&item.value)? {
            if name.key.is_some() {
                return Err(invalid("operation token list contains a keyed entry"));
            }
            names.push(scalar(&name.value)?.to_vec());
        }
        if names.is_empty() {
            return Err(invalid(
                "native operation-token writer omits empty target lists",
            ));
        }
        result.push(OperationTokens { target, names });
    }
    Ok(result)
}

fn parse_operation_phases(value: &Value) -> io::Result<Vec<Vec<u8>>> {
    let mut phases = Vec::new();
    for entry in block(value)? {
        if entry.key.is_some() {
            return Err(invalid("operation phase list contains a keyed entry"));
        }
        phases.push(scalar(&entry.value)?.to_vec());
    }
    if phases.is_empty() {
        return Err(invalid("native operation writer omits empty phase lists"));
    }
    Ok(phases)
}

fn parse_operation_slots(value: &Value) -> io::Result<Vec<OperationSlot>> {
    let mut slots = Vec::new();
    for entry in block(value)? {
        if entry.key.is_some() {
            return Err(invalid("operation slot list contains a keyed entry"));
        }
        let fields = block(&entry.value)?;
        let operative = field(fields, b"operative")?
            .map(super::typed_handle)
            .transpose()?;
        let mission = field(fields, b"mission")?
            .map(|value| block(value).map(<[Item]>::to_vec))
            .transpose()?;
        slots.push(OperationSlot { operative, mission });
    }
    if slots.is_empty() {
        return Err(invalid(
            "native operation writer omits empty assigned-slot lists",
        ));
    }
    Ok(slots)
}

fn parse_operation_resources(value: &Value) -> io::Result<Vec<OperationResource>> {
    let mut resources = Vec::new();
    for entry in block(value)? {
        let name = entry
            .key
            .as_deref()
            .filter(|name| !name.is_empty())
            .ok_or_else(|| invalid("operation resource lacks its name"))?;
        resources.push(match &entry.value {
            Value::Block(fields) => {
                if name != b"civilian_factories" {
                    return Err(invalid(
                        "operation resource block is not the civilian-factory requirement",
                    ));
                }
                OperationResource::Factories {
                    amount: integer(&required_bytes(fields, b"amount")?)?,
                    days: integer(&required_bytes(fields, b"days")?)?,
                }
            }
            value => OperationResource::Equipment {
                archetype: name.to_vec(),
                amount: Decimal::parse(scalar(value)?)?,
            },
        });
    }
    Ok(resources)
}

fn parse_operation_equipment(value: &Value) -> io::Result<super::air::EquipmentPool> {
    let fields = block(value)?;
    let allow_zero = boolean(
        field(fields, b"allow_zero_entries")?
            .ok_or_else(|| invalid("operation equipment pool lacks allow_zero_entries"))?,
    )?;
    let mut entries = Vec::new();
    for entry in fields
        .iter()
        .filter(|item| item.key.as_deref() == Some(b"equipment"))
    {
        let entry = block(&entry.value)?;
        entries.push(super::air::Equipment {
            variant: super::typed_handle(
                field(entry, b"id")?
                    .ok_or_else(|| invalid("operation equipment entry lacks its variant"))?,
            )?,
            amount: decimal(entry, b"amount")?
                .ok_or_else(|| invalid("operation equipment entry lacks its amount"))?,
        });
    }
    if !allow_zero && entries.iter().any(|entry| entry.amount.raw == 0) {
        return Err(invalid(
            "zero operation equipment entry contradicts the pool writer's omission rule",
        ));
    }
    Ok(super::air::EquipmentPool {
        entries,
        allow_zero,
    })
}

fn parse_operation_instance(definition: &[u8], items: &[Item]) -> io::Result<OperationInstance> {
    Ok(OperationInstance {
        definition: definition.to_vec(),
        id: super::object_id(items)?,
        target: required_bytes(items, b"target")?,
        target_province: field(items, b"target_provinces")?
            .map(|value| integer(scalar(value)?))
            .transpose()?,
        date: bytes(items, b"date")?
            .map(|value| GameDate::parse(&value))
            .transpose()?,
        duration: field(items, b"duration")?
            .map(|value| integer(scalar(value)?))
            .transpose()?,
        phases: field(items, b"phases")?
            .map(parse_operation_phases)
            .transpose()?,
        operative_slots: field(items, b"operative_slots")?
            .map(parse_operation_slots)
            .transpose()?,
        civilian_factories: decimal(items, b"civilian_factories")?,
        total: decimal(items, b"total")?,
        resources: field(items, b"resources")?
            .map(parse_operation_resources)
            .transpose()?,
        equipment: field(items, b"equipment")?
            .map(parse_operation_equipment)
            .transpose()?,
        terminal: field(items, b"completed")?
            .map(boolean)
            .transpose()?
            .unwrap_or(false),
        bonus: field(items, b"outcome_extra")?
            .map(boolean)
            .transpose()?
            .unwrap_or(false),
        detected: field(items, b"risk_extra")?
            .map(boolean)
            .transpose()?
            .unwrap_or(false),
        effect_description: bytes(items, b"looted")?,
    })
}

fn parse_operations(items: &[Item]) -> io::Result<Operations> {
    let finished = field(items, b"finished")?
        .map(|value| block(value).map(<[Item]>::to_vec))
        .transpose()?;
    let running = field(items, b"running")?
        .map(|value| {
            let mut instances = Vec::new();
            let mut seen_ids = std::collections::BTreeSet::new();
            for item in block(value)? {
                let definition = item
                    .key
                    .clone()
                    .filter(|name| !name.is_empty())
                    .ok_or_else(|| invalid("running operation lacks its definition name"))?;
                let instance = parse_operation_instance(&definition, block(&item.value)?)?;
                if !seen_ids.insert(instance.id) {
                    return Err(invalid("duplicate running operation id"));
                }
                instances.push(instance);
            }
            if instances.is_empty() {
                return Err(invalid("native operation writer omits empty running lists"));
            }
            Ok::<_, io::Error>(instances)
        })
        .transpose()?;
    Ok(Operations {
        priority: field(items, b"priority")?
            .map(|value| integer(scalar(value)?))
            .transpose()?,
        finished,
        running,
    })
}

pub(super) fn parse_variables(items: &[Item]) -> io::Result<Variables> {
    let mut variables = Variables::default();
    for item in items {
        let name = item
            .key
            .as_deref()
            .ok_or_else(|| invalid("saved variable lacks a literal key"))?;
        if name == b"random" {
            if let Some(words) = item.value.items() {
                if words.len() != 2 || words.iter().any(|word| word.key.is_some()) {
                    return Err(invalid(
                        "variable random metadata requires two unsigned words",
                    ));
                }
                integer::<u32>(scalar(&words[0].value)?)?;
                let seed = integer::<u32>(scalar(&words[1].value)?)?;
                if variables.seed.replace(seed).is_some() {
                    return Err(invalid("duplicate variable random metadata"));
                }
            } else {
                variables.reserved_entries += 1;
            }
            continue;
        }
        variables.entries.push(Variable {
            name: name.to_vec(),
            value: Decimal::parse(scalar(&item.value)?)?,
        });
    }
    Ok(variables)
}

fn parse_incoming_actions(items: &[Item]) -> io::Result<Vec<IncomingAction>> {
    let mut actions = Vec::new();
    for entry in items {
        let ordinal =
            integer::<u32>(entry.key.as_deref().ok_or_else(|| {
                invalid("incoming diplomatic action lacks its native index key")
            })?)?;
        let fields = block(&entry.value)?;
        let id = super::object_id(fields)?;
        let mut body = fields
            .iter()
            .filter(|item| item.key.as_deref() != Some(b"id"));
        let action = body
            .next()
            .ok_or_else(|| invalid("incoming diplomatic action lacks its action body"))?;
        if body.next().is_some() {
            return Err(invalid(
                "incoming diplomatic action carries more than one action body",
            ));
        }
        let kind = action
            .key
            .clone()
            .ok_or_else(|| invalid("incoming diplomatic action body lacks its definition name"))?;
        let fields = block(&action.value)?;
        actions.push(IncomingAction {
            ordinal,
            id,
            kind,
            action_type: integer(&required_bytes(fields, b"type")?)?,
            initiator_matters: field(fields, b"initiator_matters")?
                .map(boolean)
                .transpose()?,
            actor: required_bytes(fields, b"actor")?,
            original_actor: required_bytes(fields, b"original_actor")?,
            recipient: required_bytes(fields, b"recipient")?,
            original_recipient: required_bytes(fields, b"original_recipient")?,
            date: GameDate::parse(&required_bytes(fields, b"date")?)?,
            last_command_date: GameDate::parse(&required_bytes(fields, b"last_command_date")?)?,
        });
    }
    if actions
        .windows(2)
        .any(|pair| pair[0].ordinal >= pair[1].ordinal)
    {
        return Err(invalid(
            "incoming diplomatic action indices are not strictly increasing",
        ));
    }
    Ok(actions)
}

pub fn parse(items: &[Item]) -> io::Result<Pack> {
    parse_with_countries(items, super::CountriesView::from_root(items)?)
}

pub(super) fn parse_with_countries(
    items: &[Item],
    countries: super::CountriesView<'_>,
) -> io::Result<Pack> {
    let global_variables = field(items, b"variables")?
        .map(|value| parse_variables(block(value)?))
        .transpose()?;
    let state_variables = field(items, b"states")?
        .map(|value| {
            let mut states = BTreeMap::new();
            for item in block(value)? {
                let id = integer::<u32>(
                    item.key
                        .as_deref()
                        .ok_or_else(|| invalid("intel state lacks its numeric key"))?,
                )?;
                let variables = field(block(&item.value)?, b"variables")?
                    .map(|value| parse_variables(block(value)?))
                    .transpose()?;
                if states.insert(id, variables).is_some() {
                    return Err(invalid("duplicate state id in intel save pack"));
                }
            }
            Ok::<_, io::Error>(states)
        })
        .transpose()?;
    let country_items = countries.required()?;
    let mut countries = BTreeMap::new();
    for item in country_items {
        let tag = item
            .key
            .as_deref()
            .filter(|tag| !tag.is_empty())
            .ok_or_else(|| invalid("intel country lacks tag"))?;
        let items = block(&item.value)?;
        let country = Country {
            sources: field(items, b"intel")?.map(sources::parse).transpose()?,
            radar_source: sources::owner_reference(items, b"radar")?,
            token_source: sources::owner_reference(items, b"tokens")?,
            agency: field(items, b"intelligence_agency")?
                .map(|value| parse_agency(block(value)?))
                .transpose()?,
            diplomacy: field(items, b"diplomacy")?
                .map(|value| parse_diplomacy(tag, block(value)?))
                .transpose()?,
            flags: field(items, b"flags")?
                .map(|value| parse_flags(block(value)?))
                .transpose()?,
            variables: field(items, b"variables")?
                .map(|value| parse_variables(block(value)?))
                .transpose()?,
            incoming_actions: field(items, b"incoming_diplomatic_action")?
                .map(|value| parse_incoming_actions(block(value)?))
                .transpose()?,
            operation_tokens: field(items, b"tokens")?
                .map(|value| {
                    Ok::<_, io::Error>(OperationTokenManager {
                        operation_assets: field(block(value)?, b"operation_assets")?
                            .map(|value| parse_operation_tokens(block(value)?))
                            .transpose()?,
                    })
                })
                .transpose()?,
            operations: field(items, b"operations")?
                .map(|value| parse_operations(block(value)?))
                .transpose()?,
        };
        if countries.insert(tag.to_vec(), country).is_some() {
            return Err(invalid("duplicate country tag in intel save pack"));
        }
    }
    Ok(Pack {
        countries,
        global_variables,
        state_variables,
        strategic_operatives: field(items, b"strategic_operatives")?
            .map(|value| parse_strategic_operatives(block(value)?))
            .transpose()?,
    })
}
