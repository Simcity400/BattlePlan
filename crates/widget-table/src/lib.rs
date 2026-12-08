mod cells;
mod choices;
mod family;
mod fit;
mod layout;
mod marks;

#[cfg(test)]
pub(crate) use widget_models::table::{build, codec, valid};
pub(crate) use widget_models::table::{facts, model, order};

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
pub use cells::{date_of, formatted, name_of, text_of};
pub use choices::{Arranged, Choices, ColumnChoice, Menu, Saved, country_column, menu_of};
pub use family::{TableFamily, sort_after_click, sorted_keys, tooltip};
pub use fit::{Col as FitCol, Fit};
pub use layout::{CellOut, Geometry, Head, Mark, PaneGeo, Placed, PlacedKind, Resize, RowCx, Spoken, TableLayout, TableRows, TableState, TableTarget};
pub use widget_models::table::{
    BarsMode, BuildError, CellFacts, Col, ColumnMut, Detail, Empty, Field, Figure, FlagList, Glyph, Group, GroupId, HeadGroup, Icon, Icons, Invalid, Kind, Line, LineId, LineKind, Look, MarkCell, Narrow, NarrowMode, Order, Ordered, Paged, Pane, PaneId, Part, Ranks, RowInfo, RowMut, Scale, Segment, Status, StatusMark, Store, StoreDelta, TableBuilder, TableCell, TableModel, TableModelDelta, TableSpec, TipFigure, TipLine, TipTone, Tone, Who, Width, WinRate, compose, exact_text, kind,
};
