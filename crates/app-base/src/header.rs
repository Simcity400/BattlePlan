use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::tenures::{Tenure, Tenures};
use widget_data::TextValue;

pub const FIND_COUNTRY: &str = "Find A Country";
pub const FIND_A_COUNTRY: &str = "Find A Country…";
pub const LOADING_COUNTRIES: &str = "Loading Countries";
pub const NO_CAMPAIGN_HEADER: &str = "No campaign";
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

    pub fn has_tag(&self, tag: &str, hour: i32) -> bool {
        self.slot_of(tag, hour).is_some()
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

    pub fn is_empty_at(&self, hour: i32) -> bool {
        !self.holders.keys().any(|&slot| self.raw_tag(slot, hour).is_some())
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

#[cfg(test)]
mod tests {
    use super::*;
    use widget_data::{Bound, Reason, Text};

    #[test]
    fn unnamed_partial_tag_keeps_name_missing_reason_instead_of_repeating_tag() {
        let reason = Reason::new("The recording holds no identity for this country").unwrap();
        let partial = TextValue::Partial { text: Text::new("ZZA").unwrap(), reason: reason.clone(), bound: Bound::Partial };
        let (name, missing) = split_name("ZZA", partial);
        assert_eq!(name, None);
        assert_eq!(missing.as_deref(), Some(reason.as_str()));

        let not_recorded = TextValue::NotRecorded(reason.clone());
        let (name, missing) = split_name("ZZB", not_recorded);
        assert_eq!(name, None);
        assert_eq!(missing.as_deref(), Some(reason.as_str()));

        let known = TextValue::Known(Text::new("Zedland").unwrap());
        let (name, missing) = split_name("ZZA", known);
        assert_eq!(name.as_deref(), Some("Zedland"));
        assert_eq!(missing, None);
    }

    #[test]
    fn countries_sort_alphabetically_and_keep_each_holder_of_the_same_tag() {
        let mut identities = dataset::Identities::default();
        identities.known(0, 100);
        let tenures = Tenures::new(vec![
            Tenure { slot: 1, tag: Arc::from("ZZB"), first: 0, last: 100 },
            Tenure { slot: 2, tag: Arc::from("ZZA"), first: 0, last: 100 },
            Tenure { slot: 3, tag: Arc::from("ZZA"), first: 10, last: 29 },
        ]);
        let countries = Countries::of_tenures(&tenures, Arc::new(identities)).unwrap();
        let list = countries.at(10);
        assert_eq!(list.iter().map(|c| (c.tag.as_str(), c.slot)).collect::<Vec<_>>(), [("ZZA#2", 2), ("ZZA#3", 3), ("ZZB", 1)]);
        assert_eq!(countries.held_tag(3, 10), Some("ZZA#3"));
        assert_eq!(countries.by_tag("ZZA#3", 10).unwrap(), list[1]);
        assert!(countries.by_tag("ZZA#3", 30).is_none());
        assert_eq!(countries.held_tag(2, 30), Some("ZZA"));
        assert_eq!(countries.by_tag("ZZA", 30).unwrap().holder_key(), list[0].holder_key());
        assert_ne!(list[0].holder_key(), list[1].holder_key());
        assert!(list[0].name.is_none());
        assert!(list[0].name_missing.is_some());

        let mut identities = dataset::Identities::default();
        identities.known(0, 100);
        identities.vacant_slot("ZZA", 2, 0);
        let named = |name: &str| dataset::Identity {
            name: TextValue::Known(Text::new(name).unwrap()),
            ..dataset::Identity::unknown("ZZA", "no colour")
        };
        identities.push_slot("ZZA", 2, 15, named("South"));
        identities.push_slot("ZZA", 3, 10, named("North"));
        let countries = Countries::of_tenures(&tenures, Arc::new(identities)).unwrap();
        assert_eq!(countries.held_tag(3, 10), Some("ZZA"), "one real country and a vacant slot");
        assert_eq!(countries.held_tag(2, 10), None);
        assert_eq!(countries.by_tag("ZZA#2", 15).unwrap().label(), "South (ZZA#2)");
        assert_eq!(countries.by_tag("ZZA#3", 15).unwrap().label(), "North (ZZA#3)");
    }

    #[test]
    fn dynamic_slots_are_selectable_only_during_recorded_occupancy() {
        let mut identities = dataset::Identities::default();
        identities.known(0, 9);
        identities.vacant("D01", 0);
        identities.push("D01", 3, dataset::Identity::unknown("D01", "first country"));
        identities.vacant("D01", 8);
        identities.push("D01", 9, dataset::Identity::unknown("D01", "new country"));
        let tenures = Tenures::new(vec![
            Tenure { slot: 9, tag: Arc::from("D01"), first: 0, last: 4 },
            Tenure { slot: 9, tag: Arc::from("D01"), first: 6, last: 9 },
        ]);
        let countries = Countries::of_tenures(&tenures, Arc::new(identities)).unwrap();
        for hour in 0..=9 {
            let occupied = matches!(hour, 3 | 4 | 6 | 7 | 9);
            assert_eq!(countries.holder(9, hour).as_deref(), occupied.then_some("D01"), "hour {hour}");
            assert_eq!(countries.has_tag("D01", hour), occupied);
            assert_eq!(countries.is_empty_at(hour), !occupied);
            assert_eq!(countries.at(hour).is_empty(), !occupied);
            let (first, last) = countries.valid_range(hour);
            assert!((first..=last).all(|at| countries.at(at) == countries.at(hour)));
        }
        assert_eq!(countries.last_tag_before(9, 1), None);
        assert_eq!(countries.last_tag_before(9, 8), Some("D01"));
        assert_eq!(countries.at(9)[0].name_missing.as_deref(), Some("new country"));
        let countries = countries.with_ownership(&BTreeMap::from([(9, vec![(4, 7), (9, 9)])]));
        assert!(countries.at(4)[0].selectable);
        assert!(countries.at(6)[0].selectable, "the same holder continues after a gap in the recording");
        assert!(!countries.at(9)[0].selectable);
        assert_eq!(countries.by_tag("D01", 9).unwrap().name_missing.as_deref(), Some("new country"));
    }

    #[test]
    fn valid_range_bounds_exact_tenure_and_identity_interval() {
        let mut identities = dataset::Identities::default();
        identities.known(0, 100);
        identities.push("ZZA", 0, dataset::Identity::unknown("ZZA", "first"));
        identities.push("ZZA", 60, dataset::Identity::unknown("ZZA", "renamed"));
        let tenures = Tenures::new(vec![
            Tenure { slot: 1, tag: Arc::from("ZZA"), first: 0, last: 100 },
            Tenure { slot: 2, tag: Arc::from("ZZB"), first: 20, last: 40 },
            Tenure { slot: 2, tag: Arc::from("ZZC"), first: 70, last: 100 },
        ]);
        let countries = Countries::of_tenures(&tenures, Arc::new(identities)).unwrap();
        assert_eq!(countries.valid_range(10), (0, 19));
        assert_eq!(countries.valid_range(25), (20, 40));
        assert_eq!(countries.valid_range(50), (41, 59));
        assert_eq!(countries.valid_range(65), (60, 69));
        assert_eq!(countries.valid_range(80), (70, 100));
        for hour in 41..=59 {
            assert_eq!(countries.at(hour), countries.at(50));
        }
        assert_ne!(countries.at(59), countries.at(60));
        assert_ne!(countries.at(19), countries.at(20));
        let countries = countries.with_ownership(&BTreeMap::from([(1, vec![(0, 65), (67, 100)]), (2, vec![(20, 40)])]));
        assert!(countries.by_tag("ZZA", 20).unwrap().selectable);
        assert!(!countries.by_tag("ZZB", 20).unwrap().selectable);
        assert!(countries.by_tag("ZZC", 70).unwrap().selectable);
    }
}
