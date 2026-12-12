pub use widget_models::table::choices::{Arranged, Choices, ColumnChoice, Menu, Saved, country_column};

use crate::layout::TableState;
use crate::model::TableModel;

pub fn menu_of(model: &TableModel, state: &TableState) -> Menu {
    Menu::from_saved(model, state.saved())
}

pub fn menu_laid(model: &TableModel, state: &TableState, layout: Option<&crate::layout::TableLayout>) -> Menu {
    let mut menu = menu_of(model, state);
    let hidden = layout.map_or(&[][..], |l| l.fit.hidden.as_slice());
    for column in &mut menu.columns {
        column.cramped = column.shown && hidden.iter().any(|&c| model.columns()[c].key == column.key && !model.idle(c));
    }
    menu
}
