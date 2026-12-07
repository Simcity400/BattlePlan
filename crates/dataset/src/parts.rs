use widget_data::model::{Cell, Paint, RowKey};
use widget_data::{Art, TextValue, Value};

use crate::descriptor::{COMPOSITION, CellKind, ColumnSpec};

pub const OWNER: ColumnSpec = ColumnSpec::new("owner", CellKind::Text, "The owning country's row key in world.countries (TAG#slot)");
pub const PART: ColumnSpec = ColumnSpec::new("part", CellKind::Text, "The part's own key; empty on the owner's whole");
pub const PARENT: ColumnSpec = ColumnSpec::new("parent", CellKind::Text, "The key of the part this row splits; empty on the whole and on a part of the whole");
pub const NAME: ColumnSpec = ColumnSpec::new("name", CellKind::Text, "The part's name, or the key with the reason when the recording holds no name");
pub const PAINT: ColumnSpec = ColumnSpec::new("paint", CellKind::Paint, "The part's colour, when the recording gives one");
pub const ART: ColumnSpec = ColumnSpec::new("art", CellKind::Art, "The part's art, when the recording names one");
pub const VALUE: &str = "value";

pub const SERIES_FROM: u32 = 1 << 31;
pub const UNSPLIT: u32 = SERIES_FROM;
pub const UNSPLIT_NAME: &str = "Parts";
pub const SHARED_ID: &str = "Two parts share one series key at this hour, so neither can be told apart";

pub const fn is_series_part(part: u32) -> bool {
    part >= SERIES_FROM
}

pub fn series_id(key: &str) -> u32 {
    let mut hash: u32 = 0x811C_9DC5;
    for &byte in key.as_bytes() {
        hash = (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193);
    }
    match SERIES_FROM | (hash & (SERIES_FROM - 1)) {
        UNSPLIT => UNSPLIT + 1,
        id => id,
    }
}

pub const fn columns(value: ColumnSpec) -> [ColumnSpec; 8] {
    [OWNER, PART, PARENT, NAME, PAINT, ART, value, COMPOSITION]
}

pub struct Row<'a> {
    pub owner: &'a str,
    pub parent: Option<&'a str>,
    pub part: Option<&'a str>,
    pub name: TextValue,
    pub paint: Option<Paint>,
    pub art: Option<Art>,
    pub value: Value,
    pub composition: Option<TextValue>,
}

impl Row<'_> {
    pub fn key(&self) -> RowKey {
        match (self.part, self.parent) {
            (None, _) => RowKey::new(self.owner),
            (Some(part), None) => RowKey::new(format!("{}/{part}", self.owner)),
            (Some(part), Some(parent)) => RowKey::new(format!("{}/{parent}/{part}", self.owner)),
        }
    }

    pub fn write_cells(self, out: &mut Vec<Cell>) {
        let text = |t: Option<&str>| t.map_or(Cell::Empty, |t| Cell::Text(TextValue::from_option(Some(t), crate::rows::reason("The recording gives no key"))));
        out.extend([
            text(Some(self.owner)),
            text(self.part),
            text(self.parent),
            Cell::Text(self.name),
            self.paint.map_or(Cell::Empty, Cell::Paint),
            self.art.map_or(Cell::Empty, Cell::Art),
            Cell::Value(self.value),
            self.composition.map_or(Cell::Empty, Cell::Text),
        ]);
    }

    pub fn cells(self) -> Vec<Cell> {
        let mut out = Vec::with_capacity(8);
        self.write_cells(&mut out);
        out
    }
}
