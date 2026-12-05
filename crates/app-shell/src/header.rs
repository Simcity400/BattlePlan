use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use widget_core::TextValue;

use crate::pool::off_frame;

pub const FOLLOW_PLAYER: &str = "Follow the player";
pub const FIND_COUNTRY: &str = "Find a country";
pub const SEARCH_COUNTRIES: &str = "Search countries or tags";
pub const FIND_A_COUNTRY: &str = "Find A Country…";
pub const LOADING_COUNTRIES: &str = "Loading countries…";
pub const NO_CAMPAIGN_HEADER: &str = "No campaign";
pub const CHOOSE_COUNTRY: &str = "Choose country";
pub const HEADER: &str = "Header country";
pub const PLAYER: &str = "The player";
pub const NO_FLAG: &str = "This country has no recorded flag";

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
    idea_presets: Vec<app_state::layout::PresetEntry>,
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
    pub fn read(source: &dashboard_base::Source, branch: u64, identities: Arc<dataset::Identities>, idea_presets: Vec<app_state::layout::PresetEntry>) -> Result<Self, String> {
        off_frame();
        let query = dashboard_base::queries::query(source, branch).map_err(|error| format!("Couldn’t read the recording’s countries: {error}"))?;
        let mut holders: BTreeMap<u32, Vec<(String, i32, i32)>> = BTreeMap::new();
        for (tag, runs) in &query.holders.tags {
            for run in runs {
                if let dashboard_query::identity::Holder::Found { slot, .. } = run.holder {
                    holders.entry(slot).or_default().push((tag.clone(), run.first, run.last));
                }
            }
        }
        drop(query);
        Ok(Self { holders, identities, idea_presets })
    }

    pub fn of_tenures(tenures: &dataset::tenures::Tenures, identities: Arc<dataset::Identities>, idea_presets: Vec<app_state::layout::PresetEntry>) -> Result<Self, String> {
        if let Some(why) = tenures.why() {
            return Err(format!("Couldn’t read the recording’s countries: {why}"));
        }
        let mut holders: BTreeMap<u32, Vec<(String, i32, i32)>> = BTreeMap::new();
        for tenure in tenures.list() {
            holders.entry(tenure.slot).or_default().push((tenure.tag.to_string(), tenure.first, tenure.last));
        }
        Ok(Self { holders, identities, idea_presets })
    }

    pub fn idea_presets(&self) -> &[app_state::layout::PresetEntry] {
        &self.idea_presets
    }

    pub fn holder(&self, slot: u32, hour: i32) -> Option<String> {
        self.holders.get(&slot)?.iter().find(|(_, first, last)| (*first..=*last).contains(&hour)).map(|(tag, ..)| tag.clone())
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use widget_core::{Bound, Reason, Text};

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
        let countries = Countries { holders, identities: Arc::new(identities), idea_presets: Vec::new() };
        let list = countries.at(10);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].tag, "ZZA");
        assert_eq!(list[1].tag, "ZZB");
        assert!(list[0].name.is_none());
        assert!(list[0].name_missing.is_some());
    }
}
