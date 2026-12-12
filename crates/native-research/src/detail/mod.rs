pub mod doctrine;
pub mod project;
pub mod slot;

pub static QUERIES: &[dataset::Registration] = &[dataset::Registration::Chain(&slot::QUERY)];

pub fn query(name: &str) -> Option<dataset::Registration> {
    QUERIES.iter().copied().find(|query| query.name() == name)
}
