pub use widget_models::table::choices::{Arranged, Choices, ColumnChoice, Menu, Saved, country_column};

use crate::layout::TableState;
use crate::model::TableModel;

pub fn menu_of(model: &TableModel, state: &TableState) -> Menu {
    Menu::from_saved(model, state.saved())
}
