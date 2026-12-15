use std::sync::Arc;

use app_state::table::{Bars, ColumnChoice, RowHeight, TableChoices, TableSort};
use widget_data::value::Direction;
use widget_models::table::{BarsMode, Choices, Density, Inherited, Saved};

fn density(height: RowHeight) -> Density {
    match height {
        RowHeight::Compact => Density::Compact,
        RowHeight::Normal => Density::Normal,
        RowHeight::Comfortable => Density::Comfortable,
    }
}

fn mode(bars: Bars) -> BarsMode {
    match bars {
        Bars::Every => BarsMode::All,
        Bars::Sorted => BarsMode::Sorted,
        Bars::Off => BarsMode::Off,
    }
}

pub fn inherited(widgets: &app_state::widget_defaults::WidgetDefaults) -> Inherited {
    Inherited { density: widgets.row_height().map(density), bars: widgets.bars().map(mode), rank: widgets.table_ranks() }
}

pub fn resolved(table: &TableChoices, widgets: &app_state::widget_defaults::WidgetDefaults) -> Saved {
    let saved = saved(table);
    Saved { choices: std::sync::Arc::new(Choices { inherited: inherited(widgets), ..(*saved.choices).clone() }), ..saved }
}

pub fn saved(table: &TableChoices) -> Saved {
    let columns = table.columns.iter().map(|(key, c)| (Arc::<str>::from(key.as_str()), widget_models::table::ColumnChoice { shown: c.shown, names: c.names, width: c.width })).collect();
    let choices = Choices {
        density: table.height.map(density),
        bars: table.bars.map(mode),
        rank: table.rank,
        order: table.order.iter().map(|key| Arc::from(key.as_str())).collect(),
        columns: Arc::new(columns),
        inherited: Inherited::default(),
        opened: false,
    };
    let sort = table.sort.as_ref().map(|sort| (Arc::from(sort.column.as_str()), if sort.descending { Direction::Descending } else { Direction::Ascending }));
    Saved { choices: Arc::new(choices), sort }
}

pub fn chosen(saved: &Saved) -> TableChoices {
    let choices = &saved.choices;
    TableChoices {
        height: choices.density.map(|density| match density {
            Density::Compact => RowHeight::Compact,
            Density::Normal => RowHeight::Normal,
            Density::Comfortable => RowHeight::Comfortable,
        }),
        bars: choices.bars.map(|bars| match bars {
            BarsMode::All => Bars::Every,
            BarsMode::Sorted => Bars::Sorted,
            BarsMode::Off => Bars::Off,
        }),
        rank: choices.rank,
        sort: saved.sort.as_ref().map(|(column, direction)| TableSort { column: column.to_string(), descending: *direction == Direction::Descending }),
        order: choices.order.iter().map(ToString::to_string).collect(),
        columns: choices.columns.iter().map(|(key, c)| (key.to_string(), ColumnChoice { shown: c.shown, names: c.names, width: c.width })).collect(),
    }
}

#[cfg(test)]
mod tests {
    use app_state::table::{Bars, ColumnChoice, RowHeight, TableChoices, TableSort};

    #[test]
    fn a_tables_saved_choices_reach_the_family_and_come_back_unchanged() {
        let every = TableChoices {
            height: Some(RowHeight::Compact),
            bars: Some(Bars::Sorted),
            rank: Some(false),
            sort: Some(TableSort { column: "won".into(), descending: true }),
            order: vec!["won".into(), "commander".into()],
            columns: [("country".to_owned(), ColumnChoice { shown: Some(false), names: Some(true), width: Some(96) })].into(),
        };
        for table in [TableChoices::default(), every] {
            assert_eq!(super::chosen(&super::saved(&table)), table, "no choice is lost or invented between the layout and the table");
        }
    }
}

fn reveal_key(placement: app_state::layout::PlacementId) -> egui::Id {
    egui::Id::new(("reveal table columns", placement.0))
}

pub fn reveal_columns(ctx: &egui::Context, placement: app_state::layout::PlacementId) {
    ctx.data_mut(|data| data.insert_temp(reveal_key(placement), true));
}

pub fn revealing(ctx: &egui::Context, placement: app_state::layout::PlacementId) -> bool {
    ctx.data(|data| data.get_temp::<bool>(reveal_key(placement))).unwrap_or(false)
}

pub fn revealed(ctx: &egui::Context, placement: app_state::layout::PlacementId) {
    ctx.data_mut(|data| data.remove::<bool>(reveal_key(placement)));
}
