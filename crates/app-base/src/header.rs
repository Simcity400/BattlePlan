use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use widget_data::TextValue;

pub const FOLLOW_PLAYER: &str = "Follow The Player";
pub const FIND_COUNTRY: &str = "Find A Country";
pub const FIND_A_COUNTRY: &str = "Find A Country…";
pub const LOADING_COUNTRIES: &str = "Loading Countries";
pub const NO_CAMPAIGN_HEADER: &str = "No campaign";
pub const CHOOSE_COUNTRY: &str = "Choose Country";
pub const HEADER: &str = "Header Country";
pub const PLAYER: &str = "The player";
pub const NO_FLAG: &str = widget_core::flag::NOT_RECORDED;

#[derive(Clone, Debug, PartialEq)]
pub struct Country {
    pub tag: String,
    pub slot: u32,
    pub name: Option<String>,
    pub name_missing: Option<String>,
    pub art: Option<Arc<str>>,
}

impl Country {
    pub fn display_name(&self) -> Option<&str> {
        self.name.as_deref().map(str::trim).filter(|name| !name.is_empty())
    }

    pub fn label(&self) -> String {
        match self.display_name() {
            Some(name) => format!("{name} ({})", self.tag),
            None => self.tag.clone(),
        }
    }

    pub fn sort_key(&self) -> (String, String) {
        let primary = self.display_name().unwrap_or(&self.tag).to_lowercase();
        (primary, self.tag.clone())
    }
}

pub struct Countries {
    holders: BTreeMap<u32, Vec<(String, i32, i32)>>,
    identities: Arc<dataset::Identities>,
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
    pub fn of_tenures(tenures: &dataset::tenures::Tenures, identities: Arc<dataset::Identities>) -> Result<Self, String> {
        if let Some(why) = tenures.why() {
            return Err(format!("Couldn’t read the recording’s countries: {why}"));
        }
        let mut holders: BTreeMap<u32, Vec<(String, i32, i32)>> = BTreeMap::new();
        for tenure in tenures.list() {
            holders.entry(tenure.slot).or_default().push((tenure.tag.to_string(), tenure.first, tenure.last));
        }
        Ok(Self { holders, identities })
    }

    pub fn holder(&self, slot: u32, hour: i32) -> Option<String> {
        self.held_tag(slot, hour).map(str::to_owned)
    }

    pub fn held_tag(&self, slot: u32, hour: i32) -> Option<&str> {
        self.holders.get(&slot)?.iter().find(|(_, first, last)| (*first..=*last).contains(&hour)).map(|(tag, ..)| tag.as_str())
    }

    pub fn last_tag_before(&self, slot: u32, hour: i32) -> Option<&str> {
        self.holders.get(&slot)?.iter().filter(|(_, _, last)| *last < hour).max_by_key(|(_, _, last)| *last).map(|(tag, ..)| tag.as_str())
    }

    pub fn has_tag(&self, tag: &str, hour: i32) -> bool {
        self.slot_of(tag, hour).is_some()
    }

    fn slot_of(&self, tag: &str, hour: i32) -> Option<u32> {
        self.holders.iter().find_map(|(&slot, tenures)| {
            tenures.iter().any(|(held, first, last)| held == tag && (*first..=*last).contains(&hour)).then_some(slot)
        })
    }

    pub fn by_tag(&self, tag: &str, hour: i32) -> Option<Country> {
        self.slot_of(tag, hour).map(|slot| self.country(tag, slot, hour))
    }

    pub fn is_empty_at(&self, hour: i32) -> bool {
        !self.holders.values().flatten().any(|(_, first, last)| (*first..=*last).contains(&hour))
    }

    pub fn country(&self, tag: &str, slot: u32, hour: i32) -> Country {
        let identity = self.identities.at(tag, hour);
        let (name, name_missing) = split_name(tag, identity.name);
        Country { tag: tag.to_owned(), slot, name, name_missing, art: identity.art.map(|art| art.handle) }
    }

    pub fn at(&self, hour: i32) -> Vec<Country> {
        let mut seen = HashSet::new();
        let mut out: Vec<Country> = self
            .holders
            .keys()
            .filter_map(|slot| self.holder(*slot, hour).filter(|tag| seen.insert(tag.clone())).map(|tag| self.country(&tag, *slot, hour)))
            .collect();
        out.sort_by_key(Country::sort_key);
        out
    }

    pub fn valid_range(&self, hour: i32) -> (i32, i32) {
        let (mut first, mut last) = self.identities.valid_range(hour);
        for (_, start, end) in self.holders.values().flatten() {
            if (*start..=*end).contains(&hour) {
                first = first.max(*start);
                last = last.min(*end);
            } else if *end < hour {
                first = first.max(end.saturating_add(1));
            } else {
                last = last.min(start.saturating_sub(1));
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
    fn countries_sort_alphabetically_by_name_with_tag_fallback_and_deduplicate() {
        let mut identities = dataset::Identities::default();
        identities.known(0, 100);
        let mut holders = BTreeMap::new();
        holders.insert(1, vec![("ZZB".to_owned(), 0, 100)]);
        holders.insert(2, vec![("ZZA".to_owned(), 0, 100)]);
        holders.insert(3, vec![("ZZA".to_owned(), 0, 100)]);
        let countries = Countries { holders, identities: Arc::new(identities) };
        let list = countries.at(10);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].tag, "ZZA");
        assert_eq!(list[1].tag, "ZZB");
        assert!(list[0].name.is_none());
        assert!(list[0].name_missing.is_some());
    }

    #[test]
    fn valid_range_bounds_exact_tenure_and_identity_interval() {
        let mut identities = dataset::Identities::default();
        identities.known(0, 100);
        identities.push("ZZA", 0, dataset::Identity::unknown("ZZA", "first"));
        identities.push("ZZA", 60, dataset::Identity::unknown("ZZA", "renamed"));
        let mut holders = BTreeMap::new();
        holders.insert(1, vec![("ZZA".to_owned(), 0, 100)]);
        holders.insert(2, vec![("ZZB".to_owned(), 20, 40), ("ZZC".to_owned(), 70, 100)]);
        let countries = Countries { holders, identities: Arc::new(identities) };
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
    }
}
