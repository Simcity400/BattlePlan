use std::collections::HashSet;
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{Dataset, Fold, Hour, Input, Seed, Stored};
use dataset::rows::Population;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use replay_data::rows::TableId;
use views::{Beside, Choices, OptionKind, OptionSpec, Options, Side, Unset};
use widget_core::TextValue;
use widget_core::model::{Cell, Column, RowKey};

use crate::supremacy::resolve_region_name;

pub static SEA_REGIONS: Descriptor = Descriptor {
    name: "naval.sea-regions",
    version: 1,
    title: "Recorded sea regions",
    shape: Shape::Table,
    key: "The sea region's recorded strategic region id; one row for every region WeatherRegions holds at the hour that the recording's strategic region definitions do not name as land",
    columns: &[ColumnSpec::new("name", CellKind::Text, "The sea region's localised name from the recording's strategic region definitions, or Region <id> as partial with why").label("Sea Region")],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while WeatherRegions is not complete; a region the definitions cannot place on land or sea is kept and named Region <id> as partial with why",
};

pub static DATASET: Dataset = Dataset {
    descriptor: &SEA_REGIONS,
    inputs: &[Input { table: TableId::WeatherRegions, columns: &[], keyed: false }],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| Box::new(SeaRegions::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions))),
};

pub static SEA_CHOICES: Choices = Choices {
    dataset: &SEA_REGIONS,
    key: "",
    label: "name",
    art: None,
    group: None,
    choose: "Choose sea regions",
    find: "Find a sea region",
    every: None,
    unset: Unset::Every,
};

pub const PICKED_SEA_REGIONS: OptionSpec = OptionSpec { name: "regions", label: "Sea Regions", kind: OptionKind::Rows(&SEA_CHOICES) };

pub fn picked(options: &Options) -> Vec<u32> {
    let mut out: Vec<u32> = Vec::new();
    for region in options.rows(PICKED_SEA_REGIONS.name).iter().filter_map(|key| key.parse::<u32>().ok()) {
        if !out.contains(&region) {
            out.push(region);
        }
    }
    out
}

pub fn sea_region_label(beside: &Beside<'_>, region: u32) -> Option<TextValue> {
    let Some(Side::Read(state)) = beside.of(&SEA_REGIONS) else { return None };
    if state.missing.is_some() {
        return None;
    }
    let row = state.table.position(&RowKey::new(region.to_string()))?;
    match state.table.cell(row, 0) {
        Cell::Text(text) => Some(text.clone()),
        _ => None,
    }
}

pub fn pin_first<T>(entries: &mut Vec<T>, picked: &[u32], top: Option<u32>, region_of: impl Fn(&T) -> u32, quiet: impl Fn(u32) -> T) {
    let mut pinned: Vec<T> = Vec::with_capacity(picked.len());
    for &region in picked {
        match entries.iter().position(|entry| region_of(entry) == region) {
            Some(at) => pinned.push(entries.remove(at)),
            None => pinned.push(quiet(region)),
        }
    }
    if let Some(top) = top {
        entries.truncate(top as usize);
    }
    pinned.append(entries);
    *entries = pinned;
}

pub struct SeaRegions {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    shown: Shown<u32>,
    keys: HashSet<u32>,
    stale: bool,
}

impl SeaRegions {
    fn new(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        let columns = SEA_REGIONS.columns.iter().map(|c| Column::new(c.key, c.label)).collect();
        Self { names, definitions, shown: Shown::new(columns), keys: HashSet::new(), stale: true }
    }

    fn land(&self, region: u32) -> bool {
        matches!(self.definitions.strategic_region(region), Ok(Some(def)) if def.sea == Ok(false))
    }

    fn up(&mut self, key: u128) {
        let region = key as u32;
        if self.land(region) || !self.keys.insert(region) {
            return;
        }
        let name = resolve_region_name(region, &self.names, &self.definitions);
        self.shown.set(region, RowKey::new(region.to_string()), vec![Cell::Text(name)]);
    }

    fn down(&mut self, key: u128) {
        let region = key as u32;
        if self.keys.remove(&region) {
            self.shown.remove(region);
        }
    }

    fn forget(&mut self) {
        self.keys.clear();
        self.shown.clear();
        self.stale = true;
    }
}

impl Fold for SeaRegions {
    fn hour(&mut self, at: &Hour<'_>) {
        let table = at.input(0);
        if !table.complete() {
            if !self.stale || self.shown.shown().missing.is_none() || table.moved {
                self.forget();
                self.shown.populate(Population::default());
                self.shown.refuse(Some(Arc::from(format!("Sea regions are not known at this hour: {}", table.refusal(TableId::WeatherRegions)))));
            }
            return;
        }
        if self.stale || table.whole {
            self.forget();
            self.shown.refuse(None);
            for (_, key) in table.rows() {
                self.up(key);
            }
            self.stale = false;
        } else {
            for &(_, key) in table.deleted() {
                self.down(key);
            }
            for (_, key) in table.touched() {
                self.up(key);
            }
        }
        self.shown.populate(Population::default());
    }

    fn gap(&mut self, why: &str) {
        self.forget();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }

    fn settle(&mut self) -> bool {
        self.shown.settle()
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use dataset::definitions::{Decision, DefinitionSource, Focus, Goal, Hasher, Idea, LeaderTrait, Operation, StrategicRegion, TokenOf};
    use dataset::testing::{Campaign, recording, snapshot};
    use dataset::{Facts, Registration};
    use replay_data::rows::WeatherRegionRow;
    use timeline::Span;

    use super::*;

    struct Defs;

    impl DefinitionSource for Defs {
        fn idea(&self, _: &str) -> Result<Option<Idea>, String> { Ok(None) }
        fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
        fn decision(&self, _: &str) -> Result<Option<Decision>, String> { Ok(None) }
        fn focus(&self, _: &str) -> Result<Option<Focus>, String> { Ok(None) }
        fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
        fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> { Ok(None) }
        fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> { Ok(None) }
        fn operation(&self, _: &str) -> Result<Option<Operation>, String> { Ok(None) }

        fn strategic_region(&self, id: u32) -> Result<Option<StrategicRegion>, String> {
            Ok(match id {
                3 => Some(StrategicRegion { name_key: "ZZ_LAND_3".to_owned(), sea: Ok(false), naval_terrain: None }),
                4 => Some(StrategicRegion { name_key: "ZZ_SEA_4".to_owned(), sea: Ok(true), naval_terrain: None }),
                5 => Some(StrategicRegion { name_key: "ZZ_SEA_5".to_owned(), sea: Ok(true), naval_terrain: None }),
                6 => Some(StrategicRegion { name_key: "ZZ_UNPLACED_6".to_owned(), sea: Err("The region's provinces are not in the recording's map".to_owned()), naval_terrain: None }),
                _ => None,
            })
        }

        fn digest(&self, hash: &mut Hasher) {
            hash.update(b"naval-sea-regions-test-defs/v1");
        }
    }

    fn weather(region: u32) -> WeatherRegionRow {
        WeatherRegionRow { id: region, ..WeatherRegionRow::default() }
    }

    fn sea_campaign() -> (Campaign, Arc<Names>, Arc<Definitions>) {
        let rec = recording(1, |s, h| match h {
            0 => snapshot(s, TableId::WeatherRegions, &[weather(3), weather(4), weather(5), weather(6)]),
            1 => snapshot(s, TableId::WeatherRegions, &[weather(3), weather(4), weather(6), weather(9)]),
            _ => {}
        });
        let mut names = Names::default();
        names.insert("ZZ_SEA_4".to_owned(), "Glass Bight".to_owned());
        let names = Arc::new(names);
        let definitions = Arc::new(Definitions::with_source(Arc::new(Defs)));
        let facts = Facts { names: Arc::clone(&names), definitions: Arc::clone(&definitions), ..Facts::default() };
        (Campaign { facts, recording: rec, stretches: vec![(0, 0, 2)], span: Span::new(0, 2).unwrap(), witnessed: BTreeMap::new() }, names, definitions)
    }

    #[test]
    fn sea_regions_list_every_recorded_region_but_land_named_as_the_game_does_and_refuse_an_incomplete_hour() {
        let (campaign, names, definitions) = sea_campaign();
        let states = bake::testing::states(&campaign, Registration::Chain(&DATASET), &SEA_REGIONS.instance(SEA_REGIONS.defaults()));

        let keys = |hour: i32| -> Vec<String> { states[&hour].table.rows().iter().map(|r| r.key.as_str().to_owned()).collect() };
        let name = |hour: i32, region: &str| states[&hour].table.cell(states[&hour].table.position(&RowKey::new(region)).unwrap(), 0).clone();

        assert!(states[&0].missing.is_none());
        let mut first = keys(0);
        first.sort();
        assert_eq!(first, ["4", "5", "6"], "the land region is left out; a region the definitions cannot place is kept");
        assert!(matches!(name(0, "4"), Cell::Text(TextValue::Known(t)) if t.as_str() == "Glass Bight"));
        assert_eq!(name(0, "5"), Cell::Text(resolve_region_name(5, &names, &definitions)), "named by the shared region resolver");
        assert_eq!(name(0, "6"), Cell::Text(resolve_region_name(6, &names, &definitions)));

        let mut second = keys(1);
        second.sort();
        assert_eq!(second, ["4", "6", "9"], "a region gone from WeatherRegions leaves; one the definitions do not hold is kept, named as partial");
        assert!(matches!(name(1, "9"), Cell::Text(TextValue::Partial { text, .. }) if text.as_str() == "Region 9"));

        assert!(states[&2].missing.as_deref().is_some_and(|why| why.starts_with("Sea regions are not known at this hour")));
    }

    #[test]
    fn sea_regions_are_a_function_of_the_recording_and_pinned() {
        let (campaign, ..) = sea_campaign();
        let instance = SEA_REGIONS.instance(SEA_REGIONS.defaults());
        bake::testing::check_dataset(&campaign, Registration::Chain(&DATASET), &instance, &[1]).unwrap();
        bake::testing::assert_pin(&campaign, Registration::Chain(&DATASET), &instance, &[1], 1, "576 bytes 14c2283b7f35522d114586af02dd4afd0d02f27629c310d2204bd1545fa083d9");
    }

    #[test]
    fn pin_first_puts_picked_regions_first_in_their_order_with_quiet_rows_and_caps_only_the_rest() {
        let mut entries: Vec<(u32, &str)> = vec![(1, "a"), (2, "b"), (3, "c"), (4, "d")];
        pin_first(&mut entries, &[3, 9], Some(2), |e| e.0, |region| (region, "quiet"));
        assert_eq!(entries, [(3, "c"), (9, "quiet"), (1, "a"), (2, "b")]);

        let mut untouched: Vec<(u32, &str)> = vec![(1, "a"), (2, "b")];
        pin_first(&mut untouched, &[], None, |e| e.0, |region| (region, "quiet"));
        assert_eq!(untouched, [(1, "a"), (2, "b")]);
    }
}
