pub mod line_breakdown;
pub mod produced;

pub static QUERIES: &[dataset::Registration] = &[dataset::Registration::Chain(&produced::QUERY), dataset::Registration::Chain(&line_breakdown::QUERY)];

pub fn query(name: &str) -> Option<dataset::Registration> {
    QUERIES.iter().copied().find(|query| query.name() == name)
}
