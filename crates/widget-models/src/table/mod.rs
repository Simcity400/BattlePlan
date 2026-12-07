pub mod build;
pub mod choices;
pub mod codec;
pub mod facts;
pub mod model;
pub mod order;
pub mod valid;

pub use scene_style::Density;
pub use valid::Invalid;
pub use build::{BuildError, Col, ColumnMut, GroupId, PaneId, RowMut, TableBuilder, kind};
pub use choices::{Arranged, Choices, ColumnChoice, Menu, Saved, country_column, country_tag};
pub use facts::{CellFacts, Field, compose, name_of};
pub use model::{
    BarsMode, Detail, Empty, Figure, FlagList, Glyph, Group, HeadGroup, Icon, Icons, Kind, Look, Mark as MarkCell, Narrow, NarrowMode, Order, Paged, Pane, Part, Ranks, RowInfo, Segment, Status,
    StatusMark, Store, StoreDelta, TableCell, TableModel, TableModelDelta, TableSpec, TipFigure, TipLine, TipTone, Tone, Who, Width, WinRate,
};
pub use order::{Line, LineId, LineKind, Ordered, Scale};

pub fn exact_text(model: &TableModel, row: usize, column: usize) -> String {
    if column == model::INFO || column >= model.columns().len() || row >= model.len() {
        return String::new();
    }
    facts::compose(model, row, column, None).copy()
}
