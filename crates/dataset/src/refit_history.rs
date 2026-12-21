use crate::{Cadence, CellKind, ColumnSpec, Descriptor, Shape, categories};

pub const COUNTRY: ColumnSpec = ColumnSpec::new("country", CellKind::Text, "The tag of the country refitting, as world.countries shows it").label("Country");
pub const PARENT: ColumnSpec = ColumnSpec::new("parent", CellKind::Text, "Empty on a refit line's row; on a source design's row, the key of its refit line");
pub const TYPE: ColumnSpec = ColumnSpec::new("type", CellKind::Text, "The equipment type of the design refitted to, by its archetype, as production.spending groups it").label("Type");
pub const FROM: ColumnSpec = ColumnSpec::new("from", CellKind::Text, "On a source row, the design its ships had when read on the line; on a line's row, that design when the line had one source, else not applicable").label("Refit From");
pub const FROM_ART: ColumnSpec = ColumnSpec::new("from-art", CellKind::Art, "The icon of the design refitted from, drawn from the installed game");
pub const TO: ColumnSpec = ColumnSpec::new("to", CellKind::Text, "The design refitted to, the line's own design").label("Refit To");
pub const TO_ART: ColumnSpec = ColumnSpec::new("to-art", CellKind::Art, "The icon of the design refitted to, drawn from the installed game");
pub const SPENT: ColumnSpec = ColumnSpec::new("ic", CellKind::Value, "On a line's row, IC the line spent, ProductionLineOutput.spent_raw of its Refit rows, five decimals; not applicable on a source row, as the game spends a line's IC on the line as a whole").label("IC").unit("IC").decimals(5);
pub const REFITTED: ColumnSpec = ColumnSpec::new("refitted", CellKind::Value, "On a line's row, the ships the line delivered refitted, ProductionLineOutput.units of its Refit rows; not applicable on a source row").label("Refitted").unit("Ships");
pub const SHIPS: ColumnSpec = ColumnSpec::new("ships", CellKind::Value, "The ships read on the line with the source design, on a line's row of all its sources, from NavalRefitShips and ShipModels").label("Ships").unit("Ships");
pub const DOCKYARDS: ColumnSpec = ColumnSpec::new("dockyards", CellKind::Value, "On a running line's row, the dockyards working it now (ProductionLines.active_factories); not applicable on an ended line or a source row").label("Dockyards").unit("Dockyards");

pub const COLUMNS: [ColumnSpec; 15] = [COUNTRY, PARENT, categories::FACTORY, categories::CATEGORY, categories::CATEGORY_ART, categories::CATEGORY_KEY, TYPE, FROM, FROM_ART, TO, TO_ART, SPENT, REFITTED, SHIPS, DOCKYARDS];

pub static REFIT_HISTORY: Descriptor = Descriptor {
    name: "naval.refit-history",
    version: 9,
    title: "Naval refit history",
    shape: Shape::Table,
    key: "TAG#slot/t<archetype token>/v<design refitted to>/r<line handle> for each refit line of the country since the branch began, and that key /v<design refitted from> for each design its ships had on it; the type and design parts match production.spending's keys",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag or CountryLinks is not known. Lines are kept from the branch's start, after they end. While ProductionLineOutput, NavalRefitShips or ShipModels is not complete, what they give holds its last reading and the table says why. A line no ship of which was read has its source not recorded. IC the recording does not hold is not recorded; IC counted only since an observation began after the branch's start is at least its amount, with that date, unless it began by the campaign's first hour (Campaign.start, or NGame.START_DATE in a recording made before that was recorded or whose start the collector refused). Refitted ships with an inexact history are not recorded. A line running through hours the fold could not count (hours no session read, or the hour of a load whose run was not handed its parent's reading of it) counts its IC and refits as at least what was recorded, naming those hours. A line whose country has no recorded link, or no slot holds it, is counted as not placed",
};
