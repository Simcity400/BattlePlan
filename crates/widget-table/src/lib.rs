mod build;
mod cells;
mod choices;
mod codec;
mod facts;
mod family;
mod fit;
mod layout;
mod marks;
mod model;
mod order;
mod valid;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) mod work {
    use std::cell::Cell;
    use std::thread::LocalKey;

    thread_local! {
        pub static VISITS: Cell<usize> = const { Cell::new(0) };
    }

    pub fn add(counter: &'static LocalKey<Cell<usize>>, n: usize) {
        counter.with(|c| c.set(c.get() + n));
    }

    pub fn take(counter: &'static LocalKey<Cell<usize>>) -> usize {
        counter.with(|c| c.replace(0))
    }
}

pub use scene_style::Density;
pub use valid::Invalid;

pub use build::{BuildError, Col, ColumnMut, GroupId, PaneId, RowMut, TableBuilder, kind};
pub use cells::{date_of, formatted, name_of, text_of};
pub use choices::{Arranged, Choices, ColumnChoice, Menu, Saved, WIDTHS as COLUMN_WIDTHS, country_column};
pub use facts::{CellFacts, Field, compose};
pub use family::{TableFamily, exact_text, sort_after_click, sorted_keys, tooltip};
pub use fit::{Col as FitCol, Fit};
pub use layout::{CellOut, Geometry, Head, Mark, PaneGeo, Placed, PlacedKind, RowCx, Spoken, Resize, TableLayout, TableRows, TableState, TableTarget};
pub use model::{
    BarsMode, Detail, Empty, Figure, FlagList, Glyph, Group, HeadGroup, Icon, Icons, Kind, Look, Mark as MarkCell, Narrow, NarrowMode, Order, Paged, Pane, Part, Ranks, RowInfo, Segment, Status,
    StatusMark, Stock, StockForm, Store, StoreDelta, TableCell, TableModel, TableModelDelta, TableSpec, TipFigure, TipLine, TipTone, Tone, Who, Width, WinRate,
};
pub use order::{Line, LineId, LineKind, Ordered, Scale};
