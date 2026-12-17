
use std::io;

use engine_allocation as allocation;

fn invalid(message: &'static str) -> io::Error {
    if allocation::capture_active() {
        io::Error::from(io::ErrorKind::InvalidData)
    } else {
        io::Error::new(io::ErrorKind::InvalidData, message)
    }
}

pub const COVERAGE_POLICY_VERSION: u32 = 1;

pub fn is_campaign_uuid(bytes: &[u8]) -> bool {
    bytes.len() == 36
        && bytes.iter().enumerate().all(|(i, byte)| {
            if [8, 13, 18, 23].contains(&i) {
                *byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dlc {
    pub id: String,
    pub hash: [u8; 32],
    pub declared_checksum: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mod {
    pub id: String,
    pub display_name: String,
    pub declared_version: String,
    pub hash: [u8; 32],
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Roster {
    pub dlc: Vec<String>,
    pub mods: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Verification {
    #[default]
    Unchecked,
    Verified {
        launcher: Roster,
        memory: Roster,
    },
    Unverified {
        reason: String,
        launcher: Roster,
        memory: Roster,
    },
    Partial {
        reason: String,
        launcher: Roster,
        memory: Roster,
        loaded: Loaded,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Loaded {
    pub unproven: Roster,
    pub absent: Roster,
    pub order: Roster,
    pub shadowed: Roster,
}

impl Loaded {
    pub fn unproven(&self, dlc: bool, id: &str) -> bool {
        named(&self.unproven, dlc, id)
    }

    pub fn absent(&self, dlc: bool, id: &str) -> bool {
        named(&self.absent, dlc, id)
    }

    pub fn shadowed(&self, dlc: bool, id: &str) -> bool {
        named(&self.shadowed, dlc, id)
    }

    fn effective<'a>(&'a self, dlc: bool, expected: &'a [String], absent: &Self) -> Vec<&'a str> {
        let order = if dlc { &self.order.dlc } else { &self.order.mods };
        let order = if order.is_empty() { expected } else { order };
        order
            .iter()
            .map(String::as_str)
            .filter(|id| !self.absent(dlc, id) && !absent.absent(dlc, id))
            .collect()
    }

    fn settle(&mut self, theirs: &Self, dlc_ids: &[String], mod_ids: &[String], unsettled: &mut Vec<String>) {
        for (dlc, ids) in [(true, dlc_ids), (false, mod_ids)] {
            let before: Vec<String> = self.effective(dlc, ids, &Self::default()).into_iter().map(str::to_owned).collect();
            let held: Vec<&str> = self.effective(dlc, ids, theirs);
            let other: Vec<&str> = theirs.effective(dlc, ids, self);
            let mut differing: Vec<String> = ids
                .iter()
                .filter(|id| self.absent(dlc, id) != theirs.absent(dlc, id))
                .cloned()
                .collect();
            differing.extend(held.iter().zip(&other).filter(|(left, right)| left != right).flat_map(|(left, right)| [(*left).to_owned(), (*right).to_owned()]));
            if !dlc {
                differing.extend(theirs.unproven.mods.iter().filter(|id| ids.iter().any(|layer| same_mod_id(layer, id))).cloned());
            } else {
                differing.extend(theirs.unproven.dlc.iter().filter(|id| ids.contains(id)).cloned());
            }
            for id in differing {
                let (absent, unproven, shadowed) = if dlc {
                    (&mut self.absent.dlc, &mut self.unproven.dlc, &mut self.shadowed.dlc)
                } else {
                    (&mut self.absent.mods, &mut self.unproven.mods, &mut self.shadowed.mods)
                };
                let mounted = !absent.iter().any(|held| same_mod_id(held, &id));
                absent.retain(|held| !same_mod_id(held, &id));
                if !unproven.iter().any(|held| same_mod_id(held, &id)) {
                    if !theirs.unproven(dlc, &id) {
                        unsettled.push(format!("{} {id}", if dlc { "DLC" } else { "mod" }));
                    }
                    if mounted {
                        shadowed.push(id.clone());
                    }
                    unproven.push(id);
                }
            }
            let absent = if dlc { &self.absent.dlc } else { &self.absent.mods };
            let order = if dlc { &mut self.order.dlc } else { &mut self.order.mods };
            let observed = if dlc { &theirs.order.dlc } else { &theirs.order.mods };
            if order.is_empty() {
                if observed.is_empty() {
                    continue;
                }
                order.extend(before);
            }
            let reference = if observed.is_empty() { ids } else { observed.as_slice() };
            let held = |list: &[String], id: &str| list.iter().any(|held| if dlc { held == id } else { same_mod_id(held, id) });
            for id in ids {
                if held(absent, id) || held(order, id) {
                    continue;
                }
                let at = reference.iter().position(|seen| if dlc { seen == id } else { same_mod_id(seen, id) }).unwrap_or(reference.len());
                let after = reference[..at].iter().rev().find_map(|before| order.iter().position(|held| if dlc { held == before } else { same_mod_id(held, before) }));
                order.insert(after.map_or(0, |after| after + 1), id.clone());
            }
        }
    }
}

fn named(roster: &Roster, dlc: bool, id: &str) -> bool {
    if dlc {
        roster.dlc.iter().any(|held| held == id)
    } else {
        roster.mods.iter().any(|held| same_mod_id(held, id))
    }
}

impl Verification {
    pub fn unproven(&self) -> Option<&Roster> {
        self.loaded().map(|loaded| &loaded.unproven)
    }

    pub fn loaded(&self) -> Option<&Loaded> {
        match self {
            Self::Partial { loaded, .. } => Some(loaded),
            _ => None,
        }
    }

    pub fn whole_stack_reason(&self) -> Option<&str> {
        match self {
            Self::Verified { .. } | Self::Partial { .. } => None,
            Self::Unverified { reason, .. } => Some(reason),
            Self::Unchecked => Some("the collector did not verify the loaded content roster"),
        }
    }
}

impl Identity {
    pub fn with_sessions_loaded<'a>(&self, sessions: impl IntoIterator<Item = &'a Identity>) -> Self {
        let mut merged = self.clone();
        let dlc_ids: Vec<String> = self.dlc.iter().map(|layer| layer.id.clone()).collect();
        let mod_ids: Vec<String> = self.mods.iter().map(|layer| layer.id.clone()).collect();
        for session in sessions {
            let (theirs, reason, launcher, memory) = match &session.verification {
                Verification::Partial { reason, launcher, memory, loaded } => (loaded.clone(), Some(reason), launcher, memory),
                Verification::Verified { launcher, memory } => (Loaded::default(), None, launcher, memory),
                Verification::Unverified { .. } | Verification::Unchecked => continue,
            };
            let (held_reason, held) = match &mut merged.verification {
                Verification::Partial { reason, loaded, .. } => (reason, loaded),
                Verification::Verified { .. } if theirs == Loaded::default() => continue,
                Verification::Verified { .. } => {
                    merged.verification = Verification::Partial {
                        reason: String::new(),
                        launcher: launcher.clone(),
                        memory: memory.clone(),
                        loaded: Loaded::default(),
                    };
                    let Verification::Partial { reason, loaded, .. } = &mut merged.verification else { unreachable!() };
                    (reason, loaded)
                }
                Verification::Unverified { .. } | Verification::Unchecked => continue,
            };
            let mut unsettled = Vec::new();
            held.settle(&theirs, &dlc_ids, &mod_ids, &mut unsettled);
            for text in reason.into_iter().map(String::as_str).chain(
                (!unsettled.is_empty())
                    .then(|| format!("sessions of this recording loaded {} differently, so what they carry is withheld", unsettled.join(", ")))
                    .as_deref(),
            ) {
                if !held_reason.contains(text) {
                    if !held_reason.is_empty() {
                        held_reason.push_str("; ");
                    }
                    held_reason.push_str(text);
                }
            }
        }
        merged
    }
}

pub const WITHHELD_LAYER_HASH: [u8; 32] = *b"withheld: content not hashed\0\0\0\0";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    pub game_version: String,
    pub exe_hash: [u8; 32],
    pub exe_size: u64,
    pub vanilla_hash: [u8; 32],
    pub dlc: Vec<Dlc>,
    pub mods: Vec<Mod>,
    pub coverage_policy: u32,
    pub language: String,
    pub recorder_version: String,
    pub collector_hash: [u8; 32],
    pub verification: Verification,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SampleBoundary {
    AfterHourlyUpdate,
    EndOfHour,
}

impl SampleBoundary {
    pub const fn name(self) -> &'static str {
        match self {
            Self::AfterHourlyUpdate => "after_hourly_update",
            Self::EndOfHour => "end_of_hour",
        }
    }

    pub const fn byte(self) -> u8 {
        match self {
            Self::AfterHourlyUpdate => 0,
            Self::EndOfHour => 1,
        }
    }

    pub fn from_byte(byte: u8) -> io::Result<Self> {
        match byte {
            0 => Ok(Self::AfterHourlyUpdate),
            1 => Ok(Self::EndOfHour),
            _ => Err(invalid("unknown session sample boundary")),
        }
    }
}

impl std::fmt::Display for SampleBoundary {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.name())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[derive(replay_spool::Spooled)]
pub enum CaptureMode {
    Full,
    Map,
}

impl CaptureMode {
    pub const ALL: [Self; 2] = [Self::Full, Self::Map];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Map => "map",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.name() == name)
    }

    pub const fn byte(self) -> u8 {
        match self {
            Self::Full => 0,
            Self::Map => 1,
        }
    }

    pub fn from_byte(byte: u8) -> io::Result<Self> {
        match byte {
            0 => Ok(Self::Full),
            1 => Ok(Self::Map),
            _ => Err(invalid("unknown capture mode")),
        }
    }
}

impl std::fmt::Display for CaptureMode {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.name())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionStart {
    pub id: u64,
    pub process_id: u32,
    pub process_start_time: u64,
    pub qpc_frequency: u64,
    pub sample_boundary: SampleBoundary,
    pub capture_mode: CaptureMode,
    pub identity: Identity,
}

fn nonempty(value: &str, _field: &str) -> io::Result<()> {
    if value.trim().is_empty() || value.contains('\0') {
        return Err(invalid("identity field is empty or contains NUL"));
    }
    Ok(())
}

fn logical_id(value: &str) -> io::Result<()> {
    nonempty(value, "layer id")?;
    if value == "."
        || value == ".."
        || value
            .chars()
            .any(|c| c.is_control() || matches!(c, '/' | '\\' | ':'))
    {
        return Err(invalid(
            "layer id must be one logical identifier, without a path",
        ));
    }
    Ok(())
}

pub fn layer_id_is_valid(id: &str) -> bool {
    logical_id(id).is_ok()
}

pub fn mod_id_key(id: &str) -> &str {
    if !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()) {
        let trimmed = id.trim_start_matches('0');
        if trimmed.is_empty() { "0" } else { trimmed }
    } else {
        id
    }
}

pub fn exact_id(id: &str) -> &str {
    id
}

pub fn same_mod_id(left: &str, right: &str) -> bool {
    mod_id_key(left) == mod_id_key(right)
}

fn validate_ids<'a>(ids: impl ExactSizeIterator<Item = &'a str>, key: fn(&str) -> &str) -> io::Result<()> {
    let mut seen = allocation::vec(ids.len())?;
    for id in ids {
        logical_id(id)?;
        seen.push(key(id));
    }
    seen.sort_unstable();
    if seen.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(invalid("duplicate content layer id"));
    }
    Ok(())
}

fn string_bytes(value: &str) -> io::Result<usize> {
    allocation::add(4, value.len())
}
fn clone_strings(values: &[String]) -> io::Result<Vec<String>> {
    let mut owned = allocation::vec(values.len())?;
    for value in values {
        owned.push(allocation::string(value)?);
    }
    Ok(owned)
}

impl Roster {
    pub fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            dlc: clone_strings(&self.dlc)?,
            mods: clone_strings(&self.mods)?,
        })
    }
    pub fn encoded_bytes(&self) -> io::Result<usize> {
        self.dlc
            .iter()
            .chain(&self.mods)
            .try_fold(8, |size, id| allocation::add(size, string_bytes(id)?))
    }
    pub fn validate(&self) -> io::Result<()> {
        validate_ids(self.dlc.iter().map(String::as_str), exact_id)?;
        validate_ids(self.mods.iter().map(String::as_str), mod_id_key)
    }
}

impl Identity {
    pub fn try_roster(&self) -> io::Result<Roster> {
        let mut dlc = allocation::vec(self.dlc.len())?;
        for layer in &self.dlc {
            dlc.push(allocation::string(&layer.id)?);
        }
        let mut mods = allocation::vec(self.mods.len())?;
        for layer in &self.mods {
            mods.push(allocation::string(&layer.id)?);
        }
        Ok(Roster { dlc, mods })
    }
    pub fn try_clone(&self) -> io::Result<Self> {
        let mut dlc = allocation::vec(self.dlc.len())?;
        for layer in &self.dlc {
            dlc.push(Dlc {
                id: allocation::string(&layer.id)?,
                hash: layer.hash,
                declared_checksum: layer
                    .declared_checksum
                    .as_deref()
                    .map(allocation::string)
                    .transpose()?,
            });
        }
        let mut mods = allocation::vec(self.mods.len())?;
        for layer in &self.mods {
            mods.push(Mod {
                id: allocation::string(&layer.id)?,
                display_name: allocation::string(&layer.display_name)?,
                declared_version: allocation::string(&layer.declared_version)?,
                hash: layer.hash,
            });
        }
        let verification = match &self.verification {
            Verification::Unchecked => Verification::Unchecked,
            Verification::Verified { launcher, memory } => Verification::Verified {
                launcher: launcher.try_clone()?,
                memory: memory.try_clone()?,
            },
            Verification::Unverified {
                reason,
                launcher,
                memory,
            } => Verification::Unverified {
                reason: allocation::string(reason)?,
                launcher: launcher.try_clone()?,
                memory: memory.try_clone()?,
            },
            Verification::Partial {
                reason,
                launcher,
                memory,
                loaded,
            } => Verification::Partial {
                reason: allocation::string(reason)?,
                launcher: launcher.try_clone()?,
                memory: memory.try_clone()?,
                loaded: Loaded {
                    unproven: loaded.unproven.try_clone()?,
                    absent: loaded.absent.try_clone()?,
                    order: loaded.order.try_clone()?,
                    shadowed: loaded.shadowed.try_clone()?,
                },
            },
        };
        Ok(Self {
            game_version: allocation::string(&self.game_version)?,
            exe_hash: self.exe_hash,
            exe_size: self.exe_size,
            vanilla_hash: self.vanilla_hash,
            dlc,
            mods,
            coverage_policy: self.coverage_policy,
            language: allocation::string(&self.language)?,
            recorder_version: allocation::string(&self.recorder_version)?,
            collector_hash: self.collector_hash,
            verification,
        })
    }
    pub fn encoded_bytes(&self) -> io::Result<usize> {
        let mut bytes = 32 + 8 + 32 + 4 + 4 + 4 + 32 + 1;
        for value in [&self.game_version, &self.language, &self.recorder_version] {
            bytes = allocation::add(bytes, string_bytes(value)?)?;
        }
        for layer in &self.dlc {
            bytes = allocation::add(bytes, allocation::add(33, string_bytes(&layer.id)?)?)?;
            if let Some(value) = &layer.declared_checksum {
                bytes = allocation::add(bytes, string_bytes(value)?)?;
            }
        }
        for layer in &self.mods {
            bytes = allocation::add(bytes, 32)?;
            for value in [&layer.id, &layer.display_name, &layer.declared_version] {
                bytes = allocation::add(bytes, string_bytes(value)?)?;
            }
        }
        match &self.verification {
            Verification::Unchecked => (),
            Verification::Verified { launcher, memory } => {
                bytes = allocation::add(
                    bytes,
                    allocation::add(launcher.encoded_bytes()?, memory.encoded_bytes()?)?,
                )?;
            }
            Verification::Unverified {
                reason,
                launcher,
                memory,
            } => {
                bytes = allocation::add(bytes, string_bytes(reason)?)?;
                bytes = allocation::add(
                    bytes,
                    allocation::add(launcher.encoded_bytes()?, memory.encoded_bytes()?)?,
                )?;
            }
            Verification::Partial {
                reason,
                launcher,
                memory,
                loaded,
            } => {
                bytes = allocation::add(bytes, string_bytes(reason)?)?;
                bytes = allocation::add(
                    bytes,
                    allocation::add(launcher.encoded_bytes()?, memory.encoded_bytes()?)?,
                )?;
                for roster in [&loaded.unproven, &loaded.absent, &loaded.order, &loaded.shadowed] {
                    bytes = allocation::add(bytes, roster.encoded_bytes()?)?;
                }
            }
        }
        Ok(bytes)
    }
    pub fn roster(&self) -> Roster {
        Roster {
            dlc: self.dlc.iter().map(|layer| layer.id.clone()).collect(),
            mods: self.mods.iter().map(|layer| layer.id.clone()).collect(),
        }
    }

    pub fn validate(&self) -> io::Result<()> {
        nonempty(&self.game_version, "game version")?;
        nonempty(&self.language, "language")?;
        nonempty(&self.recorder_version, "recorder version")?;
        if self.exe_size == 0 {
            return Err(invalid("game executable size is zero"));
        }
        validate_ids(self.dlc.iter().map(|layer| layer.id.as_str()), exact_id)?;
        validate_ids(self.mods.iter().map(|layer| layer.id.as_str()), mod_id_key)?;
        for layer in &self.mods {
            nonempty(&layer.display_name, "mod display name")?;
        }
        match &self.verification {
            Verification::Unchecked => {}
            Verification::Verified { launcher, memory } => {
                launcher.validate()?;
                memory.validate()?;
                if launcher != memory
                    || launcher.dlc.len() != self.dlc.len()
                    || launcher.mods.len() != self.mods.len()
                    || launcher
                        .dlc
                        .iter()
                        .zip(&self.dlc)
                        .any(|(id, layer)| *id != layer.id)
                    || launcher
                        .mods
                        .iter()
                        .zip(&self.mods)
                        .any(|(id, layer)| *id != layer.id)
                {
                    return Err(invalid(
                        "verified rosters do not match the ordered content layers",
                    ));
                }
            }
            Verification::Unverified {
                reason,
                launcher,
                memory,
            } => {
                nonempty(reason, "unverified reason")?;
                launcher.validate()?;
                memory.validate()?;
            }
            Verification::Partial {
                reason,
                launcher,
                memory,
                loaded,
            } => {
                nonempty(reason, "partial verification reason")?;
                launcher.validate()?;
                memory.validate()?;
                let dlc = |id: &String| self.dlc.iter().any(|layer| layer.id == *id);
                let mods = |id: &String| self.mods.iter().any(|layer| same_mod_id(&layer.id, id));
                for roster in [&loaded.unproven, &loaded.absent, &loaded.order, &loaded.shadowed] {
                    roster.validate()?;
                    if !roster.dlc.iter().all(dlc) || !roster.mods.iter().all(mods) {
                        return Err(invalid("a content layer the game's loading names is not one of the session's layers"));
                    }
                }
                if loaded.absent.dlc.iter().any(|id| loaded.unproven(true, id)) || loaded.absent.mods.iter().any(|id| loaded.unproven(false, id)) {
                    return Err(invalid("a content layer is both absent and unproven"));
                }
                if !loaded.shadowed.dlc.iter().all(|id| loaded.unproven(true, id)) || !loaded.shadowed.mods.iter().all(|id| loaded.unproven(false, id)) {
                    return Err(invalid("a layer packed before it became unproven is not unproven"));
                }
                let mounted_dlc = self.dlc.iter().filter(|layer| !loaded.absent(true, &layer.id)).count();
                let mounted_mods = self.mods.iter().filter(|layer| !loaded.absent(false, &layer.id)).count();
                if (!loaded.order.dlc.is_empty() && (loaded.order.dlc.len() != mounted_dlc || loaded.order.dlc.iter().any(|id| loaded.absent(true, id))))
                    || (!loaded.order.mods.is_empty() && (loaded.order.mods.len() != mounted_mods || loaded.order.mods.iter().any(|id| loaded.absent(false, id))))
                {
                    return Err(invalid("the game's mount order does not name each mounted layer once"));
                }
            }
        }
        Ok(())
    }

    pub fn same_content(&self, other: &Self) -> bool {
        self.game_version == other.game_version
            && self.exe_hash == other.exe_hash
            && self.exe_size == other.exe_size
            && self.vanilla_hash == other.vanilla_hash
            && self.dlc == other.dlc
            && self.mods == other.mods
            && self.coverage_policy == other.coverage_policy
            && self.language == other.language
    }
}

impl SessionStart {
    pub fn encoded_bytes(&self) -> io::Result<usize> {
        allocation::add(30, self.identity.encoded_bytes()?)
    }
    pub fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            id: self.id,
            process_id: self.process_id,
            process_start_time: self.process_start_time,
            qpc_frequency: self.qpc_frequency,
            sample_boundary: self.sample_boundary,
            capture_mode: self.capture_mode,
            identity: self.identity.try_clone()?,
        })
    }
    pub fn validate(&self) -> io::Result<()> {
        if self.qpc_frequency == 0 {
            return Err(invalid("session QPC frequency is zero"));
        }
        self.identity.validate()
    }
}

#[cfg(any(test, feature = "test-support"))]
pub mod test_fixtures {
    use super::*;

    pub fn identity() -> Identity {
        Identity {
            game_version: "Synthetic version 1.2.3".into(),
            exe_hash: std::array::from_fn(|i| i as u8),
            exe_size: 55_680_632,
            vanilla_hash: [41; 32],
            dlc: vec![
                Dlc {
                    id: "dlc_alpha".into(),
                    hash: [42; 32],
                    declared_checksum: Some("declared only".into()),
                },
                Dlc {
                    id: "dlc_beta".into(),
                    hash: [43; 32],
                    declared_checksum: None,
                },
            ],
            mods: vec![
                Mod {
                    id: "2819901234".into(),
                    display_name: "Workshop mod".into(),
                    declared_version: "1.2".into(),
                    hash: [44; 32],
                },
                Mod {
                    id: "Local mod.mod".into(),
                    display_name: "Local mod".into(),
                    declared_version: String::new(),
                    hash: [45; 32],
                },
            ],
            coverage_policy: COVERAGE_POLICY_VERSION,
            language: "l_english".into(),
            recorder_version: "0.1.0".into(),
            collector_hash: [46; 32],
            verification: Verification::Unchecked,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_fixtures::identity as fixture;
    use super::*;

    #[test]
    fn campaign_uuid_accepts_original_case_and_refuses_unsafe_paths() {
        for (id, accepted) in [
            (b"21b7cc84-3028-4f65-8e0d-adf2f37ca1a6".as_slice(), true),
            (b"21B7CC84-3028-4F65-8E0D-ADF2F37CA1A6", true),
            (b"21b7CC84-3028-4f65-8E0d-aDf2f37Ca1a6", true),
            (b"00000000-0000-0000-0000-000000000000", true),
            (b"", false),
            (b"../campaign", false),
            (b"21b7cc84-3028-4f65-8e0d-adf2f37ca1a", false),
            (b"21b7cc84-3028-4f65-8e0d-adf2f37ca1a66", false),
            (b"21b7cc843028-4f65-8e0d-adf2f37ca1a6-", false),
            (b"21b7cc84_3028-4f65-8e0d-adf2f37ca1a6", false),
            (b"21b7cc84-3028-4f65-8e0d-adf2f37ca1ag", false),
            (b"21b7cc84-3028-4f65-8e0d-adf2f37ca1a/", false),
            (b"21b7cc84-3028-4f65-8e0d-adf2f37ca1a\\", false),
            (b"21b7cc84-3028-4f65-8e0d-adf2f37ca1a\0", false),
            (b"21b7cc84-3028-4f65-8e0d-adf2f37ca1a\xff", false),
        ] {
            assert_eq!(is_campaign_uuid(id), accepted, "{id:?}");
        }
    }

    #[test]
    fn a_mod_id_is_a_number_so_two_spellings_of_one_are_one_layer() {
        let mut identity = fixture();
        identity.mods[1].id = "02819901234".into();
        assert!(identity.validate().is_err());
        assert!(Roster { dlc: Vec::new(), mods: vec!["99".into(), "0099".into()] }.validate().is_err());
        assert!(Roster { dlc: Vec::new(), mods: vec!["99".into(), "098".into()] }.validate().is_ok());
    }

    #[test]
    fn content_compatibility_excludes_tools_but_preserves_layer_order() {
        let original = fixture();
        let mut changed = original.clone();
        changed.recorder_version = "new recorder".into();
        changed.collector_hash = [99; 32];
        let roster = changed.roster();
        changed.verification = Verification::Verified {
            launcher: roster.clone(),
            memory: roster,
        };
        assert!(original.same_content(&changed));
        changed.mods.reverse();
        assert!(!original.same_content(&changed));
        changed = original.clone();
        changed.dlc[0].hash[0] ^= 1;
        assert!(!original.same_content(&changed));
        changed = original.clone();
        changed.coverage_policy += 1;
        assert!(!original.same_content(&changed));
        changed = original.clone();
        changed.language = "l_french".into();
        assert!(!original.same_content(&changed));
    }
}
