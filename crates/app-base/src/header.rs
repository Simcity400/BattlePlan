use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::tenures::{Tenure, Tenures};
use widget_data::TextValue;

pub const FIND_COUNTRY: &str = "Find A Country";
pub const FIND_A_COUNTRY: &str = "Find A Country…";
pub const LOADING_COUNTRIES: &str = "Loading Countries";
pub const CHOOSE_COUNTRY: &str = "Choose Country";
pub const HEADER: &str = "Header Country";
pub const NO_FLAG: &str = widget_core::flag::NOT_RECORDED;

#[derive(Clone, Debug, PartialEq)]
pub struct Country {
    pub tag: String,
    pub slot: u32,
    pub selectable: bool,
    pub name: Option<String>,
    pub name_missing: Option<String>,
    pub art: Option<Arc<str>>,
    pub colour: Option<[u8; 3]>,
}

impl Country {
    pub fn holder_key(&self) -> String {
        let tag = self.tag.split_once('#').map_or(self.tag.as_str(), |(raw, _)| raw);
        format!("{tag}#{}", self.slot)
    }

    pub fn display_name(&self) -> Option<&str> {
        self.name.as_deref().map(str::trim).filter(|name| !name.is_empty())
    }

    pub fn label(&self) -> String {
        match self.display_name() {
            Some(name) => format!("{name} ({})", self.tag),
            None => self.tag.clone(),
        }
    }

    pub fn title(&self) -> String {
        if self.tag.contains('#') { self.label() } else { self.display_name().unwrap_or(&self.tag).to_owned() }
    }

    pub fn sort_key(&self) -> (String, String) {
        let primary = self.display_name().unwrap_or(&self.tag).to_lowercase();
        (primary, self.tag.clone())
    }
}

pub struct Countries {
    holders: BTreeMap<u32, Vec<Tenure>>,
    slots: BTreeMap<Arc<str>, BTreeMap<u32, String>>,
    identities: Arc<dataset::Identities>,
    landless: BTreeMap<u32, Vec<(i32, i32)>>,
}

fn split_name(tag: &str, value: TextValue) -> (Option<String>, Option<String>) {
    match value {
        TextValue::Known(text) => {
            let trimmed = text.as_str().trim();
            if trimmed.is_empty() { (None, None) } else { (Some(trimmed.to_owned()), None) }
        }
        TextValue::Partial { text, reason, .. } => {
            let trimmed = text.as_str().trim();
            let name = (!trimmed.is_empty() && trimmed != tag).then(|| trimmed.to_owned());
            (name, Some(reason.as_str().to_owned()))
        }
        TextValue::NotRecorded(reason) | TextValue::NotApplicable(reason) | TextValue::Pending(reason) => (None, Some(reason.as_str().to_owned())),
    }
}

impl Countries {
    pub fn of_tenures(tenures: &Tenures, identities: Arc<dataset::Identities>) -> Result<Self, String> {
        if let Some(why) = tenures.why() {
            return Err(format!("Couldn’t read the recording’s countries: {why}"));
        }
        let mut holders: BTreeMap<u32, Vec<Tenure>> = BTreeMap::new();
        let mut slots: BTreeMap<Arc<str>, BTreeMap<u32, String>> = BTreeMap::new();
        let split = dataset::holders::split_vacancies(tenures, &identities);
        for tenure in split.as_ref().unwrap_or(tenures).list() {
            holders.entry(tenure.slot).or_default().push(tenure.clone());
            slots.entry(Arc::clone(&tenure.tag)).or_default().entry(tenure.slot).or_insert_with(|| format!("{}#{}", tenure.tag, tenure.slot));
        }
        Ok(Self { holders, slots, identities, landless: BTreeMap::new() })
    }

    pub fn with_ownership(mut self, without_states: &BTreeMap<u32, Vec<(i32, i32)>>) -> Self {
        let same_country = |left: &Tenure, right: &Tenure| {
            right.first <= left.last.saturating_add(1)
                || (left.tag == right.tag && self.identities.vacancy_after_slot(&left.tag, left.slot, left.last, right.first).is_none())
        };
        for (&slot, held) in &self.holders {
            let Some(zero) = without_states.get(&slot) else { continue };
            for country in held.chunk_by(same_country) {
                let never_owned = country.iter().all(|tenure| {
                    let at = zero.partition_point(|&(_, end)| end < tenure.first);
                    zero.get(at).is_some_and(|&(start, end)| start <= tenure.first && end >= tenure.last)
                });
                if never_owned {
                    self.landless.entry(slot).or_default().extend(country.iter().map(|held| (held.first, held.last)));
                }
            }
        }
        self
    }

    pub fn holder(&self, slot: u32, hour: i32) -> Option<String> {
        self.raw_tag(slot, hour).map(str::to_owned)
    }

    fn raw_tag(&self, slot: u32, hour: i32) -> Option<&str> {
        let mut held = self.holders.get(&slot)?.iter().filter(|entry| entry.covers(hour));
        let first = held.next()?;
        held.all(|other| other.tag == first.tag).then_some(first.tag.as_ref())
    }

    pub fn held_tag(&self, slot: u32, hour: i32) -> Option<&str> {
        let tag = self.raw_tag(slot, hour)?;
        let slots = self.slots.get(tag)?;
        if slots.keys().any(|&other| other != slot && self.raw_tag(other, hour) == Some(tag)) {
            return slots.get(&slot).map(String::as_str);
        }
        Some(tag)
    }

    pub fn last_tag_before(&self, slot: u32, hour: i32) -> Option<&str> {
        let last = self.holders.get(&slot)?.iter().map(|entry| entry.last).filter(|&last| last < hour).max()?;
        self.held_tag(slot, last)
    }


    fn slot_of(&self, tag: &str, hour: i32) -> Option<u32> {
        if let Some((raw, slot)) = tag.rsplit_once('#') {
            let slot = slot.parse().ok()?;
            return (self.raw_tag(slot, hour) == Some(raw)).then_some(slot);
        }
        let mut active = self.slots.get(tag)?.keys().copied().filter(|&slot| self.raw_tag(slot, hour) == Some(tag));
        let slot = active.next()?;
        active.next().is_none().then_some(slot)
    }

    pub fn by_tag(&self, tag: &str, hour: i32) -> Option<Country> {
        self.slot_of(tag, hour).map(|slot| self.country(tag, slot, hour))
    }


    pub fn country(&self, tag: &str, slot: u32, hour: i32) -> Country {
        let raw = tag.split_once('#').map_or(tag, |(raw, _)| raw);
        let identity = self.identities.at_slot(raw, slot, hour);
        let (name, name_missing) = split_name(raw, identity.name);
        let selectable = !self.landless.get(&slot).is_some_and(|periods| periods.iter().any(|&(first, last)| (first..=last).contains(&hour)));
        let colour = match identity.paint {
            widget_data::Paint::Recorded(c) => Some([c.r(), c.g(), c.b()]),
            _ => None,
        };
        Country { tag: tag.to_owned(), slot, selectable, name, name_missing, art: identity.art.map(|art| art.handle), colour }
    }

    pub fn at(&self, hour: i32) -> Vec<Country> {
        let mut out: Vec<Country> = self
            .holders
            .keys()
            .filter_map(|&slot| self.held_tag(slot, hour).map(|tag| self.country(tag, slot, hour)))
            .collect();
        out.sort_by_key(Country::sort_key);
        out
    }

    pub fn valid_range(&self, hour: i32) -> (i32, i32) {
        let (mut first, mut last) = self.identities.valid_range(hour);
        for held in self.holders.values().flatten() {
            if held.covers(hour) {
                first = first.max(held.first);
                last = last.min(held.last);
            } else if held.last < hour {
                first = first.max(held.last.saturating_add(1));
            } else {
                last = last.min(held.first.saturating_sub(1));
            }
        }
        (first, last)
    }
}
