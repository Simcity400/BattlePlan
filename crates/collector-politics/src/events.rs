use engine_events::politics_sites as native;
use replay_data::rows::{
    GovernmentCause, PowerAction, PowerCause, PowerCurrency, PowerDailyCostKind, PowerObjectKind,
    PowerOperation, PowerOriginKind, PowerSite,
};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Power,
    Daily,
    Cost,
    Government,
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Identity {
    pub action: PowerAction,
    pub keys: [native::Literal; 3],
    pub flags: u16,
    pub words: [u32; 6],
    pub object_kind: PowerObjectKind,
    pub reference: u64,
    pub origin_kind: PowerOriginKind,
}
impl Identity {
    pub fn set(&mut self, index: usize, value: Option<u32>) {
        self.flags = (self.flags & !(1 << index)) | (u16::from(value.is_some()) << index);
        self.words[index] = value.unwrap_or(0);
    }
    pub fn value(self, index: usize) -> Option<u32> {
        (self.flags & (1 << index) != 0).then_some(self.words[index])
    }
    pub fn set_reference(&mut self, value: Option<u64>) {
        self.flags = (self.flags & !(1 << 10)) | (u16::from(value.is_some()) << 10);
        self.reference = value.unwrap_or(0);
    }
    pub fn object_reference(self) -> Option<u64> {
        (self.flags & (1 << 10) != 0).then_some(self.reference)
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn from_optional(words: [Option<u32>; 6], reference: Option<u64>) -> Self {
        let mut identity = Self::default();
        for (n, value) in words.into_iter().enumerate() {
            identity.set(n, value);
        }
        identity.set_reference(reference);
        identity
    }
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Event {
    pub kind: Kind,
    pub country: u32,
    pub instance: u32,
    pub epoch: u64,
    pub sequence: u64,
    pub hour: i32,
    pub currency: PowerCurrency,
    pub operation: PowerOperation,
    pub cause: PowerCause,
    pub site: PowerSite,
    pub before: i64,
    pub after: i64,
    pub requested: Option<i64>,
    pub identity: Identity,
    pub gross: i64,
    pub cost: i64,
    pub net: i64,
    pub component: PowerDailyCostKind,
    pub government_cause: GovernmentCause,
    pub parties: [Option<u32>; 2],
    pub actor_country: Option<u32>,
}

impl Event {
    pub fn government(
        owner: native::Owner,
        site: PowerSite,
        cause: GovernmentCause,
        mut identity: Identity,
        parties: [Option<(u32, native::Literal)>; 2],
    ) -> Self {
        for (key, party) in identity.keys.iter_mut().zip(parties) {
            *key = party.map(|(_, literal)| literal).unwrap_or_default();
        }
        Self {
            kind: Kind::Government,
            country: owner.country,
            instance: owner.instance,
            site,
            government_cause: cause,
            identity,
            parties: parties.map(|party| party.map(|(id, _)| id)),
            ..Default::default()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Drained {
    pub epoch: u64,
    pub first: u64,
    pub cursor: u64,
    pub copied: usize,
    pub bytes: usize,
    pub pending: usize,
    pub keys_required: usize,
}

pub fn government_cause(outer: GovernmentCause, inner: GovernmentCause) -> GovernmentCause {
    match outer {
        GovernmentCause::ElectionOnAction
        | GovernmentCause::CoupCompletion
        | GovernmentCause::CivilWar
        | GovernmentCause::Console => outer,
        _ => inner,
    }
}

pub fn delta_operation(cause: PowerCause, requested: Option<i64>) -> PowerOperation {
    if matches!(
        cause,
        PowerCause::FocusRefund | PowerCause::AllocationRefund
    ) {
        PowerOperation::Refund
    } else if cause != PowerCause::DailyGain && requested.is_some_and(|value| value > 0) {
        PowerOperation::Grant
    } else if requested.is_some_and(|value| value < 0) {
        PowerOperation::Subtract
    } else {
        PowerOperation::Add
    }
}

pub fn component_cause(kind: PowerDailyCostKind) -> PowerCause {
    match kind {
        PowerDailyCostKind::Relation => PowerCause::Diplomacy,
        PowerDailyCostKind::Blockade => PowerCause::Blockade,
        _ => PowerCause::DailyGain,
    }
}
