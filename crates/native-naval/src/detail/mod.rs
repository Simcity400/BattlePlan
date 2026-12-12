pub mod management;
pub mod naval_battle;

pub static QUERIES: &[dataset::Registration] = &[dataset::Registration::Chain(&management::QUERY)];

pub fn query(name: &str) -> Option<dataset::Registration> {
    QUERIES.iter().copied().find(|query| query.name() == name)
}
