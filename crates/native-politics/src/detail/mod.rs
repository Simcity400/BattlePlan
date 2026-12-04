pub mod stability_parts;

pub static QUERIES: &[dataset::Registration] = &[dataset::Registration::Chain(&stability_parts::QUERY)];

pub fn query(name: &str) -> Option<dataset::Registration> {
    QUERIES.iter().copied().find(|query| query.name() == name)
}
