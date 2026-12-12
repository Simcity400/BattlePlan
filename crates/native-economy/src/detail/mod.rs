pub mod fuel_day;

pub static QUERIES: &[dataset::Registration] = &[dataset::Registration::Chain(&fuel_day::QUERY)];

pub fn query(name: &str) -> Option<dataset::Registration> {
    QUERIES.iter().copied().find(|query| query.name() == name)
}
