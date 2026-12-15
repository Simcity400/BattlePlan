pub mod build;
pub mod choices;
pub mod codec;
pub mod facts;
pub mod feed;
pub mod model;
pub mod order;
pub mod valid;

pub use scene_style::Density;
pub use valid::Invalid;
pub use build::{BuildError, Col, ColumnMut, GroupId, PaneId, RowMut, TableBuilder, kind};
pub use choices::{Arranged, Choices, ColumnChoice, Inherited, Menu, Saved, country_column, country_tag};
pub use facts::{CellFacts, Field, compose, name_of};
pub use model::{
    Band, BandPart, BarsMode, Collect, Detail, Empty, Feed, Figure, FlagList, Fold, Glyph, Group, HeadGroup, Icon, Icons, Kind, LogLook, Look, Mark as MarkCell, Narrow, NarrowMode, Order, Paged, Pane, Part, Ranks, RowInfo, Segment, Status,
    Restates, StatusMark, Store, StoreDelta, Stored, Subject, TableCell, TableModel, TableModelDelta, TableSpec, TipFigure, TipLine, TipTone, Tone, Who, Width, WinRate,
};
pub use order::{Line, LineId, LineKind, Ordered, Scale};

pub fn exact_text(model: &TableModel, row: usize, column: usize) -> String {
    if column == model::INFO || column >= model.columns().len() || row >= model.len() {
        return String::new();
    }
    facts::compose(model, row, column, None).copy()
}

pub fn default_sorted_keys(model: &TableModel) -> Vec<widget_data::model::RowKey> {
    order::fresh(model, order::wanted(model, &None), &std::collections::BTreeMap::new()).lines.iter().filter(|l| l.is_row()).map(|l| l.key.clone()).collect()
}
