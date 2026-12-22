mod cells;
mod choices;
mod family;
mod feed;
mod fit;
mod layout;
mod marks;
mod summary;

pub(crate) use widget_models::table::{facts, model, order};

pub use scene_style::Density;
pub use cells::{date_of, formatted, name_of, text_of};
pub use choices::{Arranged, Choices, ColumnChoice, Menu, Saved, country_column, menu_laid, menu_of};
pub use family::{TableFamily, sort_after_click, sorted_keys, tooltip};
pub use fit::{Col as FitCol, Fit};
pub use layout::{CellOut, Geometry, Head, Mark, PaneGeo, Placed, PlacedKind, Resize, RowCx, Spoken, SubjectDrag, TableLayout, TableRows, TableState, TableTarget};
pub use widget_models::table::{
    Band, BandPart, BarsMode, BuildError, CellFacts, Col, ColumnMut, Collect, Detail, Empty, Field, Figure, FlagList, Glyph, Group, GroupId, HeadGroup, Icon, Icons, Invalid, Kind, Line, LineId, LineKind, Look, MarkCell, Narrow, NarrowMode, Order, Ordered, Paged, Pane, PaneId, Part, Ranks, RowInfo, RowMut, Scale, Segment, Status, StatusMark, Store, StoreDelta, Subject, TableBuilder, TableCell, TableModel, TableModelDelta, TableSpec, TipFigure, TipLine, TipTone, Tone, Who, Width, WinRate, compose, exact_text, kind,
};
