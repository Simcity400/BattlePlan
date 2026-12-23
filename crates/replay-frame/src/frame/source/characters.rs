use super::*;
use replay_data::rows::{CharacterRow, tables};

pub(super) fn rows(view: &TableView) -> Rows<'_, CharacterRow> {
    match view {
        TableView::Complete(rows) | TableView::Truncated { rows, .. } => {
            rows.rows::<tables::Characters>().unwrap_or_default().into()
        }
        _ => Rows::empty(),
    }
}
