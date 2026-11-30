use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape};

pub static SCORE: Descriptor = Descriptor {
    name: "world.score",
    version: 1,
    title: "Game score by country",
    shape: Shape::Series,
    key: "The recording's own country id, as CountryGameScores holds it; names and colours come from world.countries",
    columns: &[ColumnSpec::new("total", CellKind::Value, "The country's total game score as the recording holds it").label("Total score")],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "A score the recording does not hold is not recorded with the recording's reason; a country without a row is not recorded, never zero",
};
