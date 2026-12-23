pub use widget_models::table::choices::{Arranged, Choices, ColumnChoice, Menu, Saved, country_column};

use crate::layout::TableState;
use crate::model::TableModel;

pub(crate) fn menu_of(model: &TableModel, state: &TableState) -> Menu {
    Menu::from_saved(model, crate::choices::Saved { choices: state.choices.clone(), sort: state.sort.clone() })
}

pub fn menu_laid(model: &TableModel, state: &TableState, layout: Option<&crate::layout::TableLayout>) -> Menu {
    let mut menu = menu_of(model, state);
    let hidden = layout.map_or(&[][..], |l| l.fit.hidden.as_slice());
    let folded = layout.map_or(&[][..], |l| l.fit.folded.as_slice());
    let idle: Vec<usize> = layout.map_or(&[][..], |l| l.fit.idle.as_slice()).iter().copied().filter(|&c| model.look(c).kind.numeric()).collect();
    let held = |columns: &[usize], key: &str| columns.iter().any(|&c| &*model.columns()[c].key == key);
    for column in &mut menu.columns {
        column.cramped = column.shown && held(hidden, &column.key);
        column.unrecorded = column.shown && held(folded, &column.key);
        column.none = column.shown && !column.unrecorded && held(&idle, &column.key);
    }
    menu
}
