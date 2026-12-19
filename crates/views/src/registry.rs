use dataset::keyed::{NameKey, Named};
use dataset::{Facts, Registration};
use widget_data::model::{Cell, Column, RowKey};

use crate::View;

pub type Greyed = fn(&str, &str, Option<&str>, &dyn Fn(&str) -> Option<String>) -> Option<&'static str>;

pub struct Registry {
    pub grouped_measures: &'static [&'static View],
    pub chart_option: fn(&str, &str) -> bool,
    pub greyed: &'static [Greyed],
    pub batches: &'static [Batch],
    pub namings: &'static [Naming],
    pub labels: &'static [(&'static str, Label)],
    pub finishes: &'static [(&'static str, Finish)],
    pub unnamed: &'static [&'static str],
}

#[derive(Clone, Copy)]
pub struct Batch {
    pub datasets: &'static [Registration],
    pub views: &'static [&'static View],
}

pub type Label = fn(&Facts, &NameKey) -> Option<String>;

pub type Finish = fn(&[Column], &mut [(RowKey, Vec<Cell>)]);

pub const UNRESOLVED: &str = "This recording does not hold this name";
pub const COUNTRY_UNNAMED: &str = "This recording does not hold this country's name at that hour";
pub const UNPLACED: &str = "This recording does not hold this ace's country";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Country,
    Empty,
    Refused,
    Resolved,
    Both,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Key,
    Last,
    AfterColon,
    Cell(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    Asked,
    Cell(&'static str),
    AtMost(&'static str),
}

#[derive(Clone, Copy, Debug)]
pub struct Country {
    pub name: &'static str,
    pub paint: &'static str,
    pub art: &'static str,
    pub row: fn(&str) -> Row,
    pub refused: &'static str,
    pub part: Part,
    pub hour: When,
    pub slots: bool,
}

pub type Resolve = fn(&Facts, &str, Option<&NameKey>, i32) -> Option<Named>;
pub type ShallowResolve = fn(&Facts, &[Cell], Option<&NameKey>) -> Option<Vec<Cell>>;

#[derive(Clone, Copy, Debug)]
pub struct Resolver {
    pub key: Option<&'static str>,
    pub columns: &'static [&'static str],
    pub resolve: Resolve,
    pub pure: bool,
    pub varies: bool,
}

pub type Hides = fn(&Facts, &NameKey) -> bool;

pub type ChildColumns = fn(&NameKey) -> Option<&'static [&'static str]>;
pub type ResolveChild = fn(&Facts, &NameKey) -> Option<Vec<Cell>>;

#[derive(Clone, Copy, Debug)]
pub struct ChildNaming {
    pub columns: ChildColumns,
    pub resolve: ResolveChild,
}

#[derive(Clone, Copy, Debug)]
pub struct Numbered {
    pub column: &'static str,
    pub by: &'static str,
    pub missing: &'static str,
}

#[derive(Clone, Copy, Debug)]
pub struct Naming {
    pub dataset: &'static str,
    pub country: Option<Country>,
    pub rest: &'static str,
    pub resolver: Option<Resolver>,
    pub shallow: Option<ShallowResolve>,
    pub child: Option<ChildNaming>,
    pub hides: Option<Hides>,
    pub numbered: Option<Numbered>,
}

impl Naming {
    pub fn hidden(&self, facts: &Facts, name_key: Option<&NameKey>) -> bool {
        !facts.show_hidden && self.hides.zip(name_key).is_some_and(|(hides, key)| hides(facts, key))
    }

    pub fn country_cell(&self, key: &str) -> bool {
        self.country.is_some_and(|country| !key.is_empty() && [country.name, country.paint, country.art].contains(&key))
    }

    pub fn covers(&self, key: &str) -> bool {
        self.country_cell(key) || !self.rest.is_empty()
    }

    pub fn needs_countries(&self) -> bool {
        self.country.is_some_and(|country| country.slots)
    }

    pub fn key(&self) -> Option<&'static str> {
        self.resolver.and_then(|resolver| resolver.key)
    }

    pub fn resolves(&self, key: &str) -> bool {
        self.resolver.is_some_and(|resolver| resolver.columns.contains(&key))
    }
}
