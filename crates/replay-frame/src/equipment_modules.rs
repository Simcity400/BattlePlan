use crate::{
    frame::{DecodedFrame, TableView},
    rows::{CountryEquipmentModuleRow, TableId, tables},
    scope::{CaptureMode, NOT_IN_SESSION},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnlockedModules<'a> {
    Recorded(&'a CountryEquipmentModuleRow),
    NotRecorded(Missing<'a>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Missing<'a> {
    MadeBefore,
    OutsideCapture(CaptureMode),
    Unread(&'a str),
    NoCountry,
}

impl DecodedFrame {
    pub fn unlocked_modules(&self, country: u32) -> UnlockedModules<'_> {
        let missing = match &*self.tables[TableId::CountryEquipmentModules.index()] {
            TableView::Complete(rows) => {
                let Some(rows) = rows.rows::<tables::CountryEquipmentModules>() else {
                    return UnlockedModules::NotRecorded(Missing::Unread("the unlocked equipment module view holds another table's rows"));
                };
                return match rows.binary_search_by_key(&country, |row| row.country) {
                    Ok(index) => UnlockedModules::Recorded(&rows[index]),
                    Err(_) => UnlockedModules::NotRecorded(Missing::NoCountry),
                };
            }
            TableView::Truncated { .. } => Missing::Unread("the unlocked equipment modules were read only in part"),
            TableView::Unavailable { reason } if reason.ends_with(NOT_IN_SESSION) => Missing::MadeBefore,
            TableView::Unavailable { reason } => Missing::Unread(reason),
            TableView::NotRecorded { mode } => Missing::OutsideCapture(*mode),
        };
        UnlockedModules::NotRecorded(missing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rows::TableRows;

    fn frame(view: TableView) -> DecodedFrame {
        let mut frame = DecodedFrame {
            branch: 1,
            hour: 7,
            metrics: Default::default(),
            tables: std::array::from_fn(|index| TableView::Complete(TableRows::empty(TableId::ALL[index]))).map(Into::into),
        };
        *frame.tables[TableId::CountryEquipmentModules.index()] = view;
        frame
    }

    #[test]
    fn a_country_reads_its_tokens_and_every_gap_names_its_cause() {
        let row = |country| CountryEquipmentModuleRow { country, unlocked: vec![country, 9], newest: vec![9] };
        let complete = frame(TableView::Complete(TableRows::CountryEquipmentModules(vec![row(2), row(5), row(70)])));
        assert_eq!(complete.unlocked_modules(5), UnlockedModules::Recorded(&row(5)));
        assert_eq!(complete.unlocked_modules(6), UnlockedModules::NotRecorded(Missing::NoCountry));
        let older = frame(TableView::Unavailable { reason: format!("CountryEquipmentModules {NOT_IN_SESSION}") });
        assert_eq!(older.unlocked_modules(5), UnlockedModules::NotRecorded(Missing::MadeBefore));
        let failed = frame(TableView::Unavailable { reason: "equipment module vtable mismatch".into() });
        assert_eq!(failed.unlocked_modules(5), UnlockedModules::NotRecorded(Missing::Unread("equipment module vtable mismatch")));
        let map = frame(TableView::NotRecorded { mode: CaptureMode::Map });
        assert_eq!(map.unlocked_modules(5), UnlockedModules::NotRecorded(Missing::OutsideCapture(CaptureMode::Map)));
    }
}
